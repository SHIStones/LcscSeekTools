use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use reqwest::{Client, StatusCode, Url};
use serde_json::Value;

use crate::error::{AppError, Result};
use crate::lceda::easyeda_fallback;
use crate::lceda::models::{
    PREVIEW_FOOTPRINT_DOC_TYPE, PREVIEW_SYMBOL_DOC_TYPE, PreviewSvg, SearchItem,
};
use crate::util::nested_string;

const SEARCH_API: &str = "https://pro.lceda.cn/api/szlcsc/eda/product/list";
const COMPONENT_API: &str = "https://pro.lceda.cn/api/components";
const STEP_API: &str = "https://modules.lceda.cn/qAxj6KHrDKw4blvCG8QJPs7Y";
const OBJ_API: &str = "https://modules.lceda.cn/3dmodel";
/// The LCEDA product endpoint behind the "数据手册" preview dialog. It returns
/// the symbol and footprint drawings as ready-to-render SVG documents.
const SVGS_API: &str = "https://lceda.cn/api/products";
const MAX_REQUEST_ATTEMPTS: usize = 3;
const RETRY_BASE_DELAY_MS: u64 = 250;

/// Ready-to-render assets fetched directly from LCEDA APIs for the Preview tab.
#[derive(Debug, Clone)]
pub struct PreviewData {
    pub lcsc_id: String,
    pub title: String,
    pub symbol_svg: Option<String>,
    pub footprint_svg: Option<String>,
    pub obj_text: Option<String>,
    pub svg_notice: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LcedaClient {
    client: Client,
}

impl LcedaClient {
    pub fn new() -> Self {
        let client = Client::builder()
            .user_agent(format!("lcscseektools/{}", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(35))
            .build()
            .expect("failed to build reqwest client");
        Self { client }
    }

    pub async fn search_components(&self, keyword: &str) -> Result<Vec<SearchItem>> {
        let mut url = Url::parse(SEARCH_API)
            .map_err(|err| AppError::InvalidResponse(format!("bad search url: {err}")))?;
        url.query_pairs_mut().append_pair("wd", keyword);

        let payload = self.get_json(url.as_str()).await?;
        let Some(results) = payload.get("result").and_then(Value::as_array) else {
            return Ok(Vec::new());
        };

        let mut items = Vec::with_capacity(results.len());
        for (index, raw) in results.iter().enumerate() {
            let attrs = raw.get("attributes").unwrap_or(&Value::Null);
            items.push(SearchItem {
                index: index + 1,
                display_title: raw
                    .get("display_title")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                title: raw
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                manufacturer: attrs
                    .get("Manufacturer")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                model_uuid: attrs
                    .get("3D Model")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                raw: raw.clone(),
            });
        }

        Ok(items)
    }

    pub async fn select_item(&self, keyword: &str, index: usize) -> Result<SearchItem> {
        let items = self.search_components(keyword).await?;
        if items.is_empty() && index == 1 && is_lcsc_id_keyword(keyword) {
            return easyeda_fallback::select_item_by_lcsc_id(keyword.trim()).await;
        }
        select_from_items(keyword, index, &items)
    }

    pub async fn component_detail(&self, uuid: &str) -> Result<Value> {
        if easyeda_fallback::is_easyeda_uuid(uuid) {
            return easyeda_fallback::component_detail(uuid).await;
        }
        let mut url = Url::parse(&format!("{COMPONENT_API}/{uuid}"))
            .map_err(|err| AppError::InvalidResponse(format!("bad component url: {err}")))?;
        url.query_pairs_mut().append_pair("uuid", uuid);
        self.get_json(url.as_str()).await
    }

    pub async fn get_model_uuid(&self, item: &SearchItem) -> Result<String> {
        let Some(seed_uuid) = item.model_uuid.as_deref() else {
            return Err(AppError::MissingModelUuid);
        };
        if easyeda_fallback::is_easyeda_step_uuid(seed_uuid) {
            return Ok(seed_uuid.to_string());
        }

        let detail = self.component_detail(seed_uuid).await?;
        let code = detail
            .get("code")
            .and_then(Value::as_i64)
            .unwrap_or_default();
        if code == 0 {
            if let Some(model_uuid) = nested_string(&detail, &["result", "3d_model_uuid"]) {
                return Ok(model_uuid);
            }
        }

        Ok(seed_uuid.to_string())
    }

    pub async fn download_step_bytes(&self, model_uuid: &str) -> Result<Arc<Vec<u8>>> {
        if let Some(uuid) = easyeda_fallback::easyeda_step_uuid(model_uuid) {
            return crate::easyeda::EasyedaApi::new()
                .download_3d_step(uuid)
                .await;
        }
        let url = format!("{STEP_API}/{model_uuid}");
        Ok(Arc::new(self.get_bytes(&url).await?))
    }

    /// Downloads a model straight into `path`. A batch asks for one model per
    /// parallel part, so writing them to disk as they arrive keeps the batch's peak
    /// from following the number of parts.
    pub async fn download_step_bytes_to_file(&self, model_uuid: &str, path: &Path) -> Result<()> {
        if let Some(uuid) = easyeda_fallback::easyeda_step_uuid(model_uuid) {
            return crate::easyeda::EasyedaApi::new()
                .download_3d_step_to_file(uuid, path)
                .await;
        }
        let url = format!("{STEP_API}/{model_uuid}");
        let bytes = self.get_bytes(&url).await?;
        fs::write(path, bytes)?;
        Ok(())
    }

    pub async fn download_obj_bytes(&self, model_uuid: &str) -> Result<Vec<u8>> {
        if easyeda_fallback::is_easyeda_step_uuid(model_uuid) {
            return Err(AppError::Other(
                "OBJ download is not available for EasyEDA fallback 3D models".to_string(),
            ));
        }
        let url = format!("{OBJ_API}/{model_uuid}");
        self.get_bytes(&url).await
    }

    /// Downloads the two drawings of the online "数据手册" preview.
    ///
    /// The endpoint answers with one entry per document: `docType` 2 is the
    /// symbol (the pin drawing) and `docType` 4 the footprint (the pads). A part
    /// without a schematic answers `success=false` and a message such as
    /// "原理图未绘制", which is surfaced unchanged so the preview can explain it.
    pub async fn download_product_svgs(&self, lcsc_id: &str) -> Result<Vec<PreviewSvg>> {
        let url = format!("{SVGS_API}/{lcsc_id}/svgs");
        let payload = self.get_json(&url).await?;
        parse_product_svgs(payload)
    }

    /// Downloads the OBJ of the online 3D preview, together with the display
    /// name of the part it belongs to.
    pub async fn download_preview_obj(&self, lcsc_id: &str) -> Result<(Vec<u8>, String)> {
        let item = self.select_item(lcsc_id, 1).await?;
        let title = item.display_name().to_string();
        let model_uuid = self.get_model_uuid(&item).await?;
        let bytes = self.download_obj_bytes(&model_uuid).await?;
        Ok((bytes, title))
    }

    /// Fetches the symbol SVG, footprint SVG, and 3D OBJ directly from LCEDA
    /// endpoints without loading the full LCSC product webpage.
    pub async fn fetch_preview_data(&self, lcsc_id: &str) -> Result<PreviewData> {
        let normalized = lcsc_id.trim().to_ascii_uppercase();
        let (svgs_res, item_res) = tokio::join!(
            self.download_product_svgs(&normalized),
            self.select_item(&normalized, 1),
        );

        let (title, obj_res) = match &item_res {
            Ok(item) => {
                let title = item.display_name().to_string();
                let obj = match self.get_model_uuid(item).await {
                    Ok(uuid) => self.download_obj_bytes(&uuid).await,
                    Err(err) => Err(err),
                };
                (Some(title), obj)
            }
            Err(_) => (None, Err(AppError::MissingModelUuid)),
        };

        assemble_preview_data(&normalized, title, svgs_res, item_res.err(), obj_res)
    }

    /// Resolves the public LCSC product page that carries the preview dialog.
    ///
    /// The page lives at `item.szlcsc.com/<item>.html`; the item number is not
    /// the `C...` catalogue code, so it is read out of the datasheet URL the
    /// catalogue search returns for the part.
    pub async fn resolve_item_page_url(&self, lcsc_id: &str) -> Result<String> {
        let items = self.search_components(lcsc_id).await?;
        let item = find_exact_lcsc_id_match(lcsc_id, &items)
            .ok_or_else(|| AppError::NoResults(lcsc_id.to_string()))?;
        let datasheet = item
            .raw
            .get("attributes")
            .and_then(|attributes| attributes.get("Datasheet"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        item_page_url_from_datasheet(datasheet)
            .ok_or_else(|| AppError::Other(format!("LCSC returned no product page for {lcsc_id}")))
    }

    async fn get_json(&self, url: &str) -> Result<Value> {
        let bytes = self.get_bytes(url).await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    async fn get_bytes(&self, url: &str) -> Result<Vec<u8>> {
        let mut last_error = None;

        for attempt in 0..MAX_REQUEST_ATTEMPTS {
            match self.get_bytes_once(url).await {
                Ok(bytes) => return Ok(bytes),
                Err(err)
                    if attempt + 1 < MAX_REQUEST_ATTEMPTS && should_retry_request_error(&err) =>
                {
                    last_error = Some(err);
                    tokio::time::sleep(retry_delay_for_attempt(attempt)).await;
                }
                Err(err) => return Err(err.into()),
            }
        }

        Err(last_error
            .expect("retry loop should preserve the last error")
            .into())
    }

    async fn get_bytes_once(&self, url: &str) -> std::result::Result<Vec<u8>, reqwest::Error> {
        let response = self.client.get(url).send().await?.error_for_status()?;
        let bytes = response.bytes().await?;
        Ok(bytes.to_vec())
    }
}

fn should_retry_request_error(error: &reqwest::Error) -> bool {
    error.is_timeout() || error.is_connect() || error.status().is_some_and(is_retryable_status)
}

fn is_retryable_status(status: StatusCode) -> bool {
    matches!(status.as_u16(), 408 | 425 | 429 | 500 | 502 | 503 | 504)
}

fn retry_delay_for_attempt(attempt: usize) -> Duration {
    Duration::from_millis(RETRY_BASE_DELAY_MS.saturating_mul(1u64 << attempt.min(8)))
}

fn select_from_items(keyword: &str, index: usize, items: &[SearchItem]) -> Result<SearchItem> {
    if items.is_empty() {
        return Err(AppError::NoResults(keyword.to_string()));
    }
    if !(1..=items.len()).contains(&index) {
        return Err(AppError::InvalidIndex {
            keyword: keyword.to_string(),
            index,
            max: items.len(),
        });
    }

    if index == 1 {
        if let Some(item) = find_exact_lcsc_id_match(keyword, items) {
            return Ok(item.clone());
        }
    }

    Ok(items[index - 1].clone())
}

fn find_exact_lcsc_id_match<'a>(keyword: &str, items: &'a [SearchItem]) -> Option<&'a SearchItem> {
    let keyword = keyword.trim();
    if !is_lcsc_id_keyword(keyword) {
        return None;
    }

    items.iter().find(|item| {
        item.lcsc_id()
            .as_deref()
            .is_some_and(|lcsc_id| lcsc_id.eq_ignore_ascii_case(keyword))
    })
}

fn is_lcsc_id_keyword(keyword: &str) -> bool {
    let trimmed = keyword.trim();
    let Some(digits) = trimmed
        .strip_prefix('C')
        .or_else(|| trimmed.strip_prefix('c'))
    else {
        return false;
    };

    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
}

#[derive(serde::Deserialize)]
struct ProductSvgsResponse {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    result: Vec<ProductSvgEntry>,
}

#[derive(serde::Deserialize)]
struct ProductSvgEntry {
    #[serde(rename = "docType", default)]
    doc_type: u8,
    #[serde(default)]
    bbox: Option<crate::lceda::models::SvgBBox>,
    #[serde(default)]
    svg: String,
}

/// Turns the `/svgs` answer into the drawings the preview can render, keeping
/// the endpoint's own message when it declines to produce any.
fn parse_product_svgs(payload: Value) -> Result<Vec<PreviewSvg>> {
    let response: ProductSvgsResponse = serde_json::from_value(payload)?;
    if !response.success {
        let message = response
            .message
            .filter(|message| !message.trim().is_empty())
            .unwrap_or_else(|| "the preview endpoint returned no drawings".to_string());
        return Err(AppError::Other(message));
    }

    let mut drawings = Vec::new();
    for entry in response.result {
        if !matches!(
            entry.doc_type,
            PREVIEW_SYMBOL_DOC_TYPE | PREVIEW_FOOTPRINT_DOC_TYPE
        ) {
            continue;
        }
        if entry.svg.trim().is_empty() {
            continue;
        }
        drawings.push(PreviewSvg {
            doc_type: entry.doc_type,
            bbox: entry.bbox,
            svg: entry.svg,
        });
    }

    if drawings.is_empty() {
        return Err(AppError::Other(
            "the component has no symbol or footprint preview".to_string(),
        ));
    }
    Ok(drawings)
}

impl Default for LcedaClient {
    fn default() -> Self {
        Self::new()
    }
}

/// Turns `https://item.szlcsc.com/datasheet/<part>/<item>.html` into the
/// public product page URL. Returns `None` when the datasheet is hosted
/// elsewhere or its last path segment is not an item number.
fn item_page_url_from_datasheet(datasheet: &str) -> Option<String> {
    let trimmed = datasheet.trim();
    if !trimmed.contains("item.szlcsc.com") {
        return None;
    }
    let file = trimmed.split(['?', '#']).next()?.rsplit('/').next()?;
    let item = file.strip_suffix(".html")?;
    if item.is_empty() || !item.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(format!("https://item.szlcsc.com/{item}.html"))
}

/// Blocking form used by the embedded browser thread, which has no async
/// runtime of its own.
pub fn resolve_item_page_url_blocking(lcsc_id: &str) -> Result<String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| AppError::Other(format!("could not create a runtime: {error}")))?;
    runtime.block_on(LcedaClient::new().resolve_item_page_url(lcsc_id))
}

/// Blocking form used by the embedded preview thread to fetch SVG and 3D assets.
pub fn fetch_preview_data_blocking(lcsc_id: &str) -> Result<PreviewData> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| AppError::Other(format!("could not create a runtime: {error}")))?;
    runtime.block_on(LcedaClient::new().fetch_preview_data(lcsc_id))
}

fn assemble_preview_data(
    lcsc_id: &str,
    title: Option<String>,
    svgs_res: Result<Vec<PreviewSvg>>,
    item_err: Option<AppError>,
    obj_res: Result<Vec<u8>>,
) -> Result<PreviewData> {
    let mut symbol_svg = None;
    let mut footprint_svg = None;
    let mut svg_notice = None;

    match svgs_res {
        Ok(svgs) => {
            for entry in svgs {
                if entry.doc_type == PREVIEW_SYMBOL_DOC_TYPE && symbol_svg.is_none() {
                    symbol_svg = Some(entry.svg);
                } else if entry.doc_type == PREVIEW_FOOTPRINT_DOC_TYPE && footprint_svg.is_none() {
                    footprint_svg = Some(entry.svg);
                }
            }
        }
        Err(err) => {
            svg_notice = Some(err.to_string());
        }
    }

    let obj_text = obj_res
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .filter(|text| !text.trim().is_empty());

    let item_exists = title.is_some();
    if symbol_svg.is_none() && footprint_svg.is_none() && obj_text.is_none() && !item_exists {
        if let Some(err) = item_err {
            return Err(err);
        }
        if let Some(notice) = svg_notice {
            return Err(AppError::Other(notice));
        }
        return Err(AppError::NoResults(lcsc_id.to_string()));
    }

    Ok(PreviewData {
        lcsc_id: lcsc_id.to_string(),
        title: title.unwrap_or_else(|| lcsc_id.to_string()),
        symbol_svg,
        footprint_svg,
        obj_text,
        svg_notice,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        assemble_preview_data, is_lcsc_id_keyword, is_retryable_status,
        item_page_url_from_datasheet, parse_product_svgs, retry_delay_for_attempt,
        select_from_items,
    };
    use crate::error::AppError;
    use crate::lceda::SearchItem;
    use crate::lceda::models::{PREVIEW_FOOTPRINT_DOC_TYPE, PREVIEW_SYMBOL_DOC_TYPE, PreviewSvg};
    use reqwest::StatusCode;
    use serde_json::json;
    use std::time::Duration;

    #[test]
    fn extracts_item_page_url_from_datasheet() {
        assert_eq!(
            item_page_url_from_datasheet(
                "https://item.szlcsc.com/datasheet/2309413-1/2904207.html"
            )
            .as_deref(),
            Some("https://item.szlcsc.com/2904207.html")
        );
        assert_eq!(
            item_page_url_from_datasheet("https://atta.szlcsc.com/upload/pdf/te.pdf"),
            None
        );
        assert_eq!(
            item_page_url_from_datasheet(
                "https://item.szlcsc.com/datasheet/2309413-1/not-a-number.html"
            ),
            None
        );
    }

    #[test]
    fn selects_exact_lcsc_id_match_for_default_index() {
        let items = vec![
            item(1, "Almost Match", "C20400"),
            item(2, "Exact Match", "C2040"),
        ];

        let selected = select_from_items("C2040", 1, &items).expect("select exact item");
        assert_eq!(selected.display_name(), "Exact Match");
        assert_eq!(selected.index, 2);
    }

    #[test]
    fn explicit_non_default_index_keeps_index_selection() {
        let items = vec![item(1, "Exact Match", "C2040"), item(2, "Other", "C9999")];

        let selected = select_from_items("C2040", 2, &items).expect("select indexed item");
        assert_eq!(selected.display_name(), "Other");
        assert_eq!(selected.index, 2);
    }

    #[test]
    fn recognizes_exact_lcsc_id_keywords() {
        assert!(is_lcsc_id_keyword("C2040"));
        assert!(is_lcsc_id_keyword(" c2040 "));
        assert!(!is_lcsc_id_keyword("C"));
        assert!(!is_lcsc_id_keyword("C20A40"));
        assert!(!is_lcsc_id_keyword("RP2040"));
    }

    #[test]
    fn retries_transient_http_status_codes() {
        for status in [
            StatusCode::REQUEST_TIMEOUT,
            StatusCode::TOO_EARLY,
            StatusCode::TOO_MANY_REQUESTS,
            StatusCode::INTERNAL_SERVER_ERROR,
            StatusCode::BAD_GATEWAY,
            StatusCode::SERVICE_UNAVAILABLE,
            StatusCode::GATEWAY_TIMEOUT,
        ] {
            assert!(
                is_retryable_status(status),
                "expected retryable status: {status}"
            );
        }
    }

    #[test]
    fn does_not_retry_permanent_http_status_codes() {
        for status in [
            StatusCode::BAD_REQUEST,
            StatusCode::UNAUTHORIZED,
            StatusCode::FORBIDDEN,
            StatusCode::NOT_FOUND,
            StatusCode::UNPROCESSABLE_ENTITY,
        ] {
            assert!(
                !is_retryable_status(status),
                "expected non-retryable status: {status}"
            );
        }
    }

    #[test]
    fn retry_delay_grows_per_attempt() {
        assert_eq!(retry_delay_for_attempt(0), Duration::from_millis(250));
        assert_eq!(retry_delay_for_attempt(1), Duration::from_millis(500));
        assert_eq!(retry_delay_for_attempt(2), Duration::from_millis(1000));
    }

    #[test]
    fn parses_symbol_and_footprint_drawings() {
        let payload = json!({
            "success": true,
            "result": [
                {
                    "docType": 2,
                    "bbox": {"x": 347.2, "y": -2.8, "width": 105.5, "height": 1375.5},
                    "svg": "<svg viewBox=\"337.2 -12.8 125.5 1395.5\"></svg>"
                },
                {
                    "docType": 4,
                    "bbox": {"x": 3904.0, "y": 2916.0, "width": 307.5, "height": 103.7},
                    "svg": "<svg viewBox=\"3894 2906 327.5 123.7\"></svg>"
                }
            ]
        });

        let drawings = parse_product_svgs(payload).expect("parse the drawings");
        assert_eq!(drawings.len(), 2);
        assert_eq!(drawings[0].doc_type, PREVIEW_SYMBOL_DOC_TYPE);
        assert_eq!(drawings[1].doc_type, PREVIEW_FOOTPRINT_DOC_TYPE);
        assert_eq!(drawings[0].bbox.map(|bbox| bbox.width), Some(105.5));
    }

    #[test]
    fn keeps_the_endpoint_message_when_it_declines() {
        let error = parse_product_svgs(json!({
            "success": false,
            "message": "原理图未绘制"
        }))
        .expect_err("a declined preview is an error");

        assert!(error.to_string().contains("原理图未绘制"));
    }

    #[test]
    fn ignores_unknown_document_types_and_empty_drawings() {
        let payload = json!({
            "success": true,
            "result": [
                {"docType": 3, "svg": "<svg/>"},
                {"docType": 2, "svg": "  "}
            ]
        });

        assert!(parse_product_svgs(payload).is_err());
    }

    fn item(index: usize, display_title: &str, lcsc_id: &str) -> SearchItem {
        SearchItem {
            index,
            display_title: display_title.to_string(),
            title: String::new(),
            manufacturer: String::new(),
            model_uuid: None,
            raw: json!({"product_code": lcsc_id}),
        }
    }

    #[test]
    fn assembles_preview_even_when_3d_model_is_missing() {
        let data = assemble_preview_data(
            "C194673",
            Some("W5100S-L".to_string()),
            Ok(vec![PreviewSvg {
                doc_type: PREVIEW_SYMBOL_DOC_TYPE,
                bbox: None,
                svg: "<svg/>".to_string(),
            }]),
            None,
            Err(AppError::MissingModelUuid),
        )
        .expect("svgs alone should still preview");

        assert_eq!(data.symbol_svg.as_deref(), Some("<svg/>"));
        assert!(data.footprint_svg.is_none());
        assert!(data.obj_text.is_none());
    }

    #[test]
    fn surfaces_no_results_when_neither_svgs_nor_item_exist() {
        let err = assemble_preview_data(
            "C999999999",
            None,
            Err(AppError::Other("no drawings".to_string())),
            Some(AppError::NoResults("C999999999".to_string())),
            Err(AppError::MissingModelUuid),
        )
        .expect_err("missing component must error");

        assert!(err.to_string().contains("no results found"));
    }
}
