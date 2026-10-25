use serde_json::Value;

use crate::util::{nested_string, sanitize_filename};

#[derive(Debug, Clone)]
pub struct SearchItem {
    pub index: usize,
    pub display_title: String,
    pub title: String,
    pub manufacturer: String,
    pub model_uuid: Option<String>,
    pub raw: Value,
}

impl SearchItem {
    pub fn display_name(&self) -> &str {
        if !self.display_title.is_empty() {
            &self.display_title
        } else if !self.title.is_empty() {
            &self.title
        } else {
            "component"
        }
    }

    pub fn lcsc_id(&self) -> Option<String> {
        nested_string(&self.raw, &["product_code"])
            .filter(|value| !value.trim().is_empty())
            .or_else(|| nested_string(&self.raw, &["attributes", "Supplier Part"]))
            .filter(|value| !value.trim().is_empty())
    }

    pub fn choose_step_filename(&self) -> String {
        let base = nested_string(&self.raw, &["footprint", "display_title"])
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| self.display_name().to_string());
        format!("{}.step", sanitize_filename(&base))
    }

    pub fn choose_obj_basename(&self) -> String {
        sanitize_filename(if !self.title.is_empty() {
            &self.title
        } else {
            self.display_name()
        })
    }

    pub fn symbol_uuid(&self) -> Option<String> {
        nested_string(&self.raw, &["symbol", "uuid"])
            .or_else(|| nested_string(&self.raw, &["attributes", "Symbol"]))
    }

    pub fn footprint_uuid(&self) -> Option<String> {
        nested_string(&self.raw, &["footprint", "uuid"])
            .or_else(|| nested_string(&self.raw, &["attributes", "Footprint"]))
    }
}

/// One drawing of the preview dialog: `docType` 2 is the symbol, 4 the footprint.
#[derive(Debug, Clone)]
pub struct PreviewSvg {
    pub doc_type: u8,
    pub bbox: Option<SvgBBox>,
    pub svg: String,
}

/// The `bbox` object the preview endpoint returns next to the SVG.
#[derive(Debug, Clone, Copy, Default, serde::Deserialize, serde::Serialize)]
pub struct SvgBBox {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The document type of the preview drawings.
pub const PREVIEW_SYMBOL_DOC_TYPE: u8 = 2;
/// The document type of the preview drawings.
pub const PREVIEW_FOOTPRINT_DOC_TYPE: u8 = 4;

#[cfg(test)]
mod tests {
    use super::SearchItem;
    use serde_json::json;

    #[test]
    fn prefers_product_code_for_lcsc_id() {
        let item = SearchItem {
            index: 1,
            display_title: "TYPE-C".to_string(),
            title: String::new(),
            manufacturer: String::new(),
            model_uuid: None,
            raw: json!({
                "product_code": "C2765186",
                "attributes": {
                    "Supplier Part": "C123"
                }
            }),
        };

        assert_eq!(item.lcsc_id().as_deref(), Some("C2765186"));
    }

    #[test]
    fn falls_back_to_supplier_part_for_lcsc_id() {
        let item = SearchItem {
            index: 1,
            display_title: "TYPE-C".to_string(),
            title: String::new(),
            manufacturer: String::new(),
            model_uuid: None,
            raw: json!({
                "attributes": {
                    "Supplier Part": "C2765186"
                }
            }),
        };

        assert_eq!(item.lcsc_id().as_deref(), Some("C2765186"));
    }
}
