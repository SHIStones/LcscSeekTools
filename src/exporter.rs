use crate::altium::schlib::SymbolStyle;
use crate::altium::workflow::download_step;
use crate::batch::{BatchOptions, BatchSummary, export_batch};
use crate::cli::KicadVersion;
use crate::config::SymbolConfig;
use crate::kicad::{
    KicadBatchOptions, KicadBatchSummary, KicadExportOptions, KicadLibraryOptions,
    export_kicad_batch,
};
use crate::lceda::LcedaClient;
use futures_util::stream::{self, StreamExt};
use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::monitor::{ExportProgressCallback, ExportProgressState, MonitorState};

const DEFAULT_LIBRARY_NAME: &str = "LcscSeekToolsMerged";
const DEFAULT_OUTPUT_DIR: &str = "export";

pub struct ExportRequest {
    pub ids: Vec<String>,
    pub target: String,
    pub output_path: String,
    pub mode: String,
    pub merge: bool,
    pub append: bool,
    pub library_name: String,
    pub parallel: usize,
    pub continue_on_error: bool,
    pub lcsc_english: bool,
    pub force: bool,
    pub libpkg_enabled: bool,
    pub libpkg_dir: String,
    pub libpkg_name: String,
    pub libpkg_existing: String,
    /// Symbol Settings snapshot taken when the request was built.
    pub symbol: SymbolConfig,
}

impl ExportRequest {
    /// The request the current settings describe for `ids`.
    ///
    /// Both the export page and the desktop quick panel build their requests
    /// here, so a one-off export from the panel uses exactly the options the
    /// page shows.
    pub fn from_state(state: &crate::monitor::MonitorState, ids: Vec<String>) -> Self {
        Self {
            ids,
            target: state.export_target.clone(),
            output_path: state.export_output_path.clone(),
            mode: if state.export_target == "kicad" {
                state.export_kicad_mode.clone()
            } else {
                state.export_mode.clone()
            },
            merge: state.export_merge,
            append: state.export_append,
            library_name: state.export_library_name.clone(),
            parallel: state.export_parallel,
            continue_on_error: state.export_continue_on_error,
            lcsc_english: state.export_lcsc_english,
            force: state.export_force,
            libpkg_enabled: state.export_libpkg,
            libpkg_dir: state.export_libpkg_dir.clone(),
            libpkg_name: state.export_libpkg_name.clone(),
            libpkg_existing: state.export_libpkg_existing.clone(),
            symbol: state.symbol.clone(),
        }
    }
}

pub fn spawn_export(state: Arc<Mutex<MonitorState>>, req: ExportRequest) {
    if req.ids.is_empty() {
        return;
    }
    if let Ok(mut s) = state.lock() {
        if s.export_running {
            return;
        }
        s.export_running = true;
        s.export_last_result = None;
        s.export_progress = Some(ExportProgressState {
            current: 0,
            total: req.ids.len(),
            message: "Preparing export...".to_string(),
        });
    }

    std::thread::spawn(move || {
        let started_at = Instant::now();
        let input_path = if is_kicad_target(&req) {
            None
        } else {
            Some(create_temp_input_path())
        };
        let result: Result<(String, Vec<String>), String> = (|| {
            if let Some(path) = &input_path {
                write_ids_file(path, &req.ids)?;
            }
            set_progress(&state, running_message(&req), 0, req.ids.len());
            if !is_kicad_target(&req) {
                if normalize_altium_mode(&req.mode) == "3d" {
                    return run_altium_3d_api(&req, &state, started_at);
                }
                let input_path = input_path
                    .as_ref()
                    .ok_or_else(|| "missing export batch input path".to_string())?;
                return run_altium_api(
                    &req,
                    input_path,
                    started_at,
                    progress_callback(state.clone()),
                );
            }

            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map_err(|err| err.to_string())?;
            runtime.block_on(async {
                let summary = export_kicad_batch(build_kicad_batch_options(
                    &req,
                    Some(progress_callback(state.clone())),
                ))
                .await
                .map_err(|e| e.to_string())?;
                let succeeded = succeeded_ids_from_batch(&req.ids, &summary.failed_ids);
                Ok((
                    format_kicad_summary(&req, &summary, started_at.elapsed()),
                    succeeded,
                ))
            })
        })();

        if let Some(path) = &input_path {
            let _ = fs::remove_file(path);
        }

        let (message, succeeded_ids) = match result {
            Ok((message, succeeded)) => (message, succeeded),
            Err(err) => (format_error(&req, &err, started_at.elapsed()), Vec::new()),
        };

        if let Ok(mut s) = state.lock() {
            s.export_running = false;
            s.export_progress = None;
            s.export_last_result = Some(message.clone());
            if !succeeded_ids.is_empty() {
                s.remove_matched_ids(&succeeded_ids);
            }
            s.add_debug_log(message);
        }
    });
}

fn set_progress(
    state: &Arc<Mutex<MonitorState>>,
    message: impl Into<String>,
    current: usize,
    total: usize,
) {
    if let Ok(mut s) = state.lock() {
        s.export_progress = Some(ExportProgressState {
            current,
            total,
            message: message.into(),
        });
    }
}

fn running_message(req: &ExportRequest) -> String {
    let count = req.ids.len();
    if is_kicad_target(req) {
        format!("Running export KiCad batch for {} items...", count)
    } else if normalize_altium_mode(&req.mode) == "3d" {
        format!("Downloading Altium 3D models for {} items...", count)
    } else if req.merge && req.append {
        format!("Appending into merged export library ({} items)...", count)
    } else if req.merge {
        format!("Merging {} export items...", count)
    } else {
        format!("Running export batch for {} items...", count)
    }
}

fn create_temp_input_path() -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "lcscseektools_export_ids_{}_{}.txt",
        std::process::id(),
        stamp
    ))
}

fn write_ids_file(path: &PathBuf, ids: &[String]) -> Result<(), String> {
    let mut file = BufWriter::new(fs::File::create(path).map_err(|e| e.to_string())?);
    for id in ids {
        writeln!(file, "{}", id).map_err(|e| e.to_string())?;
    }
    file.flush().map_err(|e| e.to_string())
}

fn run_altium_api(
    req: &ExportRequest,
    input_path: &Path,
    started_at: Instant,
    progress: ExportProgressCallback,
) -> Result<(String, Vec<String>), String> {
    // A package that cannot be resolved fails before anything is downloaded:
    // exporting into the wrong folder is worse than not exporting at all.
    let libpkg = if req.libpkg_enabled {
        Some(
            crate::libpkg::resolve(&req.libpkg_dir, &req.libpkg_name, &req.libpkg_existing)
                .map_err(|error| error.to_string())?,
        )
    } else {
        None
    };

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|err| err.to_string())?;
    runtime.block_on(async {
        let client = LcedaClient::new();
        let summary = export_batch(
            &client,
            build_batch_options(req, &input_path.to_path_buf(), Some(progress), libpkg),
        )
        .await
        .map_err(|e| e.to_string())?;
        let succeeded = succeeded_ids_from_batch(&req.ids, &summary.failed_ids);
        Ok((
            format_altium_summary(req, &summary, started_at.elapsed()),
            succeeded,
        ))
    })
}

fn run_altium_3d_api(
    req: &ExportRequest,
    state: &Arc<Mutex<MonitorState>>,
    started_at: Instant,
) -> Result<(String, Vec<String>), String> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|err| err.to_string())?;
    runtime.block_on(async {
        let client = LcedaClient::new();
        let output = PathBuf::from(normalize_output_path(&req.output_path));
        let total = req.ids.len();
        let force = req.force;
        let parallel = req.parallel.max(1);
        let mut jobs = stream::iter(req.ids.clone().into_iter().map(|id| {
            let client = client.clone();
            let output = output.clone();
            async move {
                let result = async {
                    let item = client.select_item(&id, 1).await?;
                    download_step(&client, &item, &output, force).await
                }
                .await;
                (id, result)
            }
        }))
        .buffer_unordered(parallel);

        let mut success = 0usize;
        let mut failed = Vec::new();
        let mut failed_ids = Vec::new();
        let mut completed = 0usize;
        while let Some((id, result)) = jobs.next().await {
            completed += 1;
            match result {
                Ok(_) => success += 1,
                Err(error) => {
                    failed.push(format!("{id}: {error}"));
                    failed_ids.push(id);
                }
            }
            set_progress(
                state,
                format!("Downloading 3D models: {completed}/{total}"),
                completed,
                total,
            );
        }

        let mut lines = vec![
            if failed.is_empty() {
                "Status: Success".to_string()
            } else {
                "Status: Completed with errors".to_string()
            },
            "Target: Altium".to_string(),
            format!("Elapsed: {}", format_duration(started_at.elapsed())),
            format!(
                "export Altium 3D batch complete. Total: {} | Skipped: 0 | Success: {} | Failed: {}",
                total,
                success,
                failed.len(),
            ),
            "Targets: 3D".to_string(),
            format!("Output directory: {}", output.display()),
            format!("Parallel: {parallel}"),
        ];
        if !failed_ids.is_empty() {
            lines.push(format!("Failed IDs: {}", failed_ids.join(", ")));
            lines.push("Failure details:".to_string());
            for detail in &failed {
                lines.push(format!("- {detail}"));
            }
        }
        let succeeded = succeeded_ids_from_batch(&req.ids, &failed_ids);
        Ok((lines.join("\n"), succeeded))
    })
}

fn build_batch_options(
    req: &ExportRequest,
    input_path: &PathBuf,
    progress: Option<ExportProgressCallback>,
    libpkg: Option<crate::libpkg::LibPkgPaths>,
) -> BatchOptions {
    let mode = normalize_altium_mode(&req.mode);
    // A package is always written as a pair, and always merged into whatever
    // the two libraries already hold: that is what makes a second export add
    // to the package instead of replacing it.
    let package = libpkg.is_some();
    let append = package || (req.append && req.merge);
    let output = match &libpkg {
        Some(paths) => paths.directory(),
        None => PathBuf::from(normalize_output_path(&req.output_path)),
    };
    // The package's own name reads better in the progress lines than the
    // temporary ids file the batch is fed from.
    let library_name = match &libpkg {
        Some(paths) => paths
            .package
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned()),
        None => effective_library_name(req),
    };
    BatchOptions {
        input: input_path.clone(),
        output,
        schlib: package || mode == "schlib",
        pcblib: package || mode == "pcblib",
        full: package || mode == "full",
        merge: req.merge || package,
        append,
        library_name,
        parallel: req.parallel.max(1),
        continue_on_error: req.continue_on_error,
        english_metadata: req.lcsc_english,
        force: req.force,
        schematic_style: SymbolStyle::from_config(&req.symbol),
        progress,
        libpkg,
    }
}

fn build_kicad_batch_options(
    req: &ExportRequest,
    progress: Option<ExportProgressCallback>,
) -> KicadBatchOptions {
    let mode = normalize_kicad_mode(&req.mode);
    KicadBatchOptions {
        ids: req.ids.clone(),
        library: KicadLibraryOptions {
            output: PathBuf::from(normalize_output_path(&req.output_path)),
            library_name: Some(resolve_library_name(req)),
            symbol_lib: None,
            footprint_lib: None,
            model_lib: None,
        },
        export: KicadExportOptions {
            symbol: mode == "symbol",
            footprint: mode == "footprint",
            model_3d: mode == "3d",
            full: mode == "full",
            force: req.force,
            kicad_version: KicadVersion::V6,
        },
        english_metadata: req.lcsc_english,
        parallel: req.parallel.max(1),
        continue_on_error: req.continue_on_error,
        append: req.append,
        progress,
    }
}

fn progress_callback(state: Arc<Mutex<MonitorState>>) -> ExportProgressCallback {
    Arc::new(move |current, total, subject| {
        set_progress(
            &state,
            format!("{current}/{total}: {subject}"),
            current,
            total,
        );
    })
}

fn is_kicad_target(req: &ExportRequest) -> bool {
    normalize_target(&req.target) == "kicad"
}

fn normalize_target(target: &str) -> &str {
    match target.trim().to_ascii_lowercase().as_str() {
        "kicad" => "kicad",
        _ => "altium",
    }
}

fn normalize_altium_mode(mode: &str) -> &str {
    match mode.trim().to_ascii_lowercase().as_str() {
        "schlib" => "schlib",
        "pcblib" => "pcblib",
        "3d" => "3d",
        _ => "full",
    }
}

fn normalize_kicad_mode(mode: &str) -> &str {
    match mode.trim().to_ascii_lowercase().as_str() {
        "symbol" => "symbol",
        "footprint" => "footprint",
        "3d" => "3d",
        _ => "full",
    }
}

fn normalize_output_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        DEFAULT_OUTPUT_DIR.to_string()
    } else {
        trimmed.to_string()
    }
}

fn effective_library_name(req: &ExportRequest) -> Option<String> {
    if !is_kicad_target(req) && !req.merge {
        return None;
    }

    Some(resolve_library_name(req))
}

fn resolve_library_name(req: &ExportRequest) -> String {
    let trimmed = req.library_name.trim();
    if trimmed.is_empty() {
        DEFAULT_LIBRARY_NAME.to_string()
    } else {
        trimmed.to_string()
    }
}

fn format_altium_summary(req: &ExportRequest, summary: &BatchSummary, elapsed: Duration) -> String {
    let mut lines = vec![
        if summary.failed == 0 {
            "Status: Success".to_string()
        } else {
            "Status: Completed with errors".to_string()
        },
        "Target: Altium".to_string(),
        format!("Elapsed: {}", format_duration(elapsed)),
        format!(
            "export Altium batch complete. Total: {} | Skipped: {} | Success: {} | Failed: {}",
            summary.total, summary.skipped, summary.success, summary.failed,
        ),
    ];

    lines.push(format!(
        "Targets: {} | Merge: {} | Parallel: {}",
        mode_label(req),
        merge_label(req),
        req.parallel.max(1),
    ));

    lines.push(format!(
        "Continue on error: {} | LCSC English: {} | Force: {}",
        yes_no(req.continue_on_error),
        yes_no(req.lcsc_english),
        yes_no(req.force),
    ));

    if req.merge {
        lines.push(format!(
            "Library name: {}",
            effective_library_name(req).unwrap_or_else(|| DEFAULT_LIBRARY_NAME.to_string())
        ));
    }

    if !summary.failed_ids.is_empty() {
        lines.push(format!("Failed IDs: {}", summary.failed_ids.join(", ")));
    }

    if summary.generated_files.is_empty() {
        lines.push(format!("Output directory: {}", summary.output.display()));
        if !req.merge {
            lines.push(format!("Folders: {}", target_folders(req).join(", ")));
        }
    } else {
        for path in &summary.generated_files {
            lines.push(format!("Generated: {}", path.display()));
        }
    }

    lines.join("\n")
}

fn format_kicad_summary(
    req: &ExportRequest,
    summary: &KicadBatchSummary,
    elapsed: Duration,
) -> String {
    let mut lines = vec![
        if summary.failed == 0 {
            "Status: Success".to_string()
        } else {
            "Status: Completed with errors".to_string()
        },
        "Target: KiCad".to_string(),
        format!("Elapsed: {}", format_duration(elapsed)),
        format!(
            "export KiCad batch complete. Total: {} | Skipped: {} | Success: {} | Failed: {}",
            summary.total, summary.skipped, summary.success, summary.failed,
        ),
    ];

    lines.push(format!(
        "Targets: {} | Parallel: {}",
        mode_label(req),
        req.parallel.max(1),
    ));

    lines.push(format!(
        "Continue on error: {} | LCSC English: {} | Force: {}",
        yes_no(req.continue_on_error),
        yes_no(req.lcsc_english),
        yes_no(req.force),
    ));

    lines.push(format!("Library name: {}", resolve_library_name(req)));
    lines.push(format!(
        "Stage totals: fetch {} | metadata {} | symbol {} | footprint {} | 3d {}",
        format_duration(summary.timings.component_fetch),
        format_duration(summary.timings.metadata),
        format_duration(summary.timings.symbol),
        format_duration(summary.timings.footprint),
        format_duration(summary.timings.model_3d),
    ));
    lines.push(format!(
        "3D models: written {} | skipped {} | missing {}",
        summary.models.written, summary.models.skipped, summary.models.missing
    ));

    if !summary.failed_ids.is_empty() {
        lines.push(format!("Failed IDs: {}", summary.failed_ids.join(", ")));
    }

    if !summary.failure_details.is_empty() {
        lines.push("Failure details:".to_string());
        for detail in &summary.failure_details {
            lines.push(format!("- {}", detail));
        }
    }

    if summary.generated_files.is_empty() {
        lines.push(format!("Output directory: {}", summary.output.display()));
        lines.push(format!("Folders: {}", target_folders(req).join(", ")));
    } else {
        for path in &summary.generated_files {
            lines.push(format!("Generated: {}", path.display()));
        }
    }

    lines.join("\n")
}

fn format_duration(duration: Duration) -> String {
    let total_ms = duration.as_millis();
    if total_ms < 60_000 {
        return format!("{}.{:02}s", total_ms / 1_000, (total_ms % 1_000) / 10);
    }

    let total_secs = duration.as_secs();
    let hours = total_secs / 3_600;
    let minutes = (total_secs % 3_600) / 60;
    let seconds = total_secs % 60;
    if hours > 0 {
        format!("{hours:02}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

fn format_error(req: &ExportRequest, error: &str, elapsed: Duration) -> String {
    let target = if is_kicad_target(req) {
        "KiCad"
    } else {
        "Altium"
    };
    let failed_ids = crate::extract::extract_lcsc_ids(error);
    let mut lines = vec![
        "Status: Failed".to_string(),
        format!("Target: {target}"),
        format!("Elapsed: {}", format_duration(elapsed)),
    ];
    let trimmed_error = error.trim();
    if !trimmed_error.is_empty() {
        lines.push(trimmed_error.to_string());
    }
    if !failed_ids.is_empty() {
        lines.push(format!("Failed IDs: {}", failed_ids.join(", ")));
    }
    lines.push(format!("Targets: {}", mode_label(req)));
    lines.push(format!(
        "Output directory: {}",
        normalize_output_path(&req.output_path)
    ));
    lines.push(format!(
        "Library name: {}",
        effective_library_name(req).unwrap_or_else(|| DEFAULT_LIBRARY_NAME.to_string())
    ));
    lines.join("\n")
}

fn mode_label(req: &ExportRequest) -> &'static str {
    if is_kicad_target(req) {
        match normalize_kicad_mode(&req.mode) {
            "symbol" => "Symbol",
            "footprint" => "Footprint",
            "3d" => "3D",
            _ => "Full",
        }
    } else {
        match normalize_altium_mode(&req.mode) {
            "schlib" => "SchLib",
            "pcblib" => "PcbLib",
            "3d" => "3D",
            _ => "Full",
        }
    }
}

fn merge_label(req: &ExportRequest) -> &'static str {
    match (req.merge, req.append) {
        (true, true) => "ON (append)",
        (true, false) => "ON",
        _ => "OFF",
    }
}

fn target_folders(req: &ExportRequest) -> Vec<&'static str> {
    if is_kicad_target(req) {
        match normalize_kicad_mode(&req.mode) {
            "symbol" => vec!["*.kicad_sym"],
            "footprint" => vec!["*.pretty"],
            "3d" => vec!["*.3dshapes"],
            _ => vec!["*.kicad_sym", "*.pretty", "*.3dshapes"],
        }
    } else {
        match normalize_altium_mode(&req.mode) {
            "schlib" => vec!["schlib"],
            "pcblib" => vec!["pcblib"],
            "3d" => vec!["*.step"],
            _ => vec!["schlib", "pcblib"],
        }
    }
}

fn yes_no(value: bool) -> &'static str {
    if value { "ON" } else { "OFF" }
}

fn succeeded_ids_from_batch(requested: &[String], failed: &[String]) -> Vec<String> {
    requested
        .iter()
        .filter(|id| {
            let trimmed = id.trim();
            !trimmed.is_empty()
                && !failed
                    .iter()
                    .any(|bad| bad.trim().eq_ignore_ascii_case(trimmed))
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{ExportRequest, format_error, succeeded_ids_from_batch};
    use crate::monitor::MonitorState;
    use std::time::Duration;

    #[test]
    fn keeps_only_ids_not_reported_as_failed() {
        let requested = vec!["C194673".to_string(), "C2040".to_string()];
        let failed = vec!["c2040".to_string()];
        assert_eq!(
            succeeded_ids_from_batch(&requested, &failed),
            vec!["C194673".to_string()]
        );
    }

    #[test]
    fn error_summary_preserves_reason_even_when_ids_are_mentioned() {
        let state = MonitorState::new();
        let req = ExportRequest::from_state(&state, vec!["C194673".to_string()]);
        let formatted = format_error(
            &req,
            "C194673: io error: Access is denied",
            Duration::from_millis(50),
        );
        assert!(formatted.contains("C194673: io error: Access is denied"));
        assert!(formatted.contains("Failed IDs: C194673"));
    }
}
