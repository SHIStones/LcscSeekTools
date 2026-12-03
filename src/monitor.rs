//! The component ids the user has imported, and the settings the exporter reads.
//!
//! The list is filled by the Monitor page's manual import; nothing watches the
//! clipboard any more, so this state only ever holds what was pasted in.

use chrono::Local;
use std::collections::HashSet;
use std::sync::Arc;

use crate::extract::extract_lcsc_ids;

pub type ExportProgressCallback = Arc<dyn Fn(usize, usize, &str) + Send + Sync>;

pub fn normalize_path_string(path: &str) -> String {
    path.replace('\\', "/")
}

#[derive(Clone, serde::Serialize)]
pub struct MatchedEntry {
    pub lcsc_id: String,
    pub first_seen: String,
    pub last_seen: String,
    pub count: usize,
    pub source_text: String,
}

#[derive(Clone)]
pub struct ExportProgressState {
    pub current: usize,
    pub total: usize,
    pub message: String,
}

pub struct MonitorState {
    pub history: Vec<(String, String)>,
    pub matched: Vec<MatchedEntry>,
    /// The first id of the most recent import: what the Preview tab shows.
    pub latest_imported: Option<String>,
    pub match_debug_log: Vec<String>,
    pub export_target: String,
    pub export_output_path: String,
    pub export_last_result: Option<String>,
    pub export_running: bool,
    pub export_progress: Option<ExportProgressState>,
    pub export_mode: String,
    pub export_kicad_mode: String,
    pub export_merge: bool,
    pub export_append: bool,
    pub export_library_name: String,
    pub export_parallel: usize,
    pub export_continue_on_error: bool,
    pub export_lcsc_english: bool,
    pub export_force: bool,
    /// Integrated library package settings; only Altium exports read them.
    pub export_libpkg: bool,
    pub export_libpkg_dir: String,
    pub export_libpkg_name: String,
    pub export_libpkg_existing: String,
    /// Symbol Settings, mirrored into every export request built from this state.
    pub symbol: crate::config::SymbolConfig,
}

impl MonitorState {
    pub fn new() -> Self {
        Self {
            history: Vec::new(),
            matched: Vec::new(),
            latest_imported: None,
            match_debug_log: Vec::new(),
            export_target: "altium".to_string(),
            export_output_path: "export".to_string(),
            export_last_result: None,
            export_running: false,
            export_progress: None,
            export_mode: "full".to_string(),
            export_kicad_mode: "full".to_string(),
            export_merge: false,
            export_append: false,
            export_library_name: "LcscSeekToolsMerged".to_string(),
            export_parallel: 4,
            export_continue_on_error: false,
            export_lcsc_english: false,
            export_force: false,
            export_libpkg: false,
            export_libpkg_dir: normalize_path_string(
                &crate::libpkg::default_directory().to_string_lossy(),
            ),
            export_libpkg_name: crate::libpkg::DEFAULT_PACKAGE_NAME.to_string(),
            export_libpkg_existing: String::new(),
            symbol: crate::config::SymbolConfig::default(),
        }
    }

    pub fn add_debug_log(&mut self, msg: String) {
        self.match_debug_log.insert(0, msg);
        if self.match_debug_log.len() > 50 {
            self.match_debug_log.pop();
        }
    }

    /// Import text the user pasted into the Monitor page.
    ///
    /// Every LCSC id in the text is collected; the text itself is kept as a
    /// history entry so the user can see what they brought in and when.
    pub fn import_text(&mut self, content: String) -> bool {
        let trimmed = content.trim().to_string();
        if trimmed.is_empty() {
            return false;
        }

        self.record_import(trimmed);
        true
    }

    fn record_import(&mut self, trimmed: String) {
        let timestamp = Local::now().format("%H:%M:%S").to_string();
        self.add_debug_log(format!(
            "Manual import: {}",
            trimmed.chars().take(50).collect::<String>()
        ));

        self.history.insert(0, (timestamp.clone(), trimmed.clone()));
        if self.history.len() > 50 {
            self.history.pop();
        }

        let extracted_ids = extract_lcsc_ids(&trimmed);
        if let Some(first) = extracted_ids.first() {
            self.latest_imported = Some(first.clone());
        }
        if extracted_ids.is_empty() {
            self.add_debug_log("No match found".to_string());
        } else {
            let mut new_count = 0usize;
            let mut existing_count = 0usize;
            for extracted in extracted_ids {
                if let Some(entry) = self
                    .matched
                    .iter_mut()
                    .find(|entry| entry.lcsc_id == extracted)
                {
                    entry.last_seen = timestamp.clone();
                    entry.count += 1;
                    entry.source_text = trimmed.clone();
                    existing_count += 1;
                } else {
                    self.matched.insert(
                        0,
                        MatchedEntry {
                            lcsc_id: extracted,
                            first_seen: timestamp.clone(),
                            last_seen: timestamp.clone(),
                            count: 1,
                            source_text: trimmed.clone(),
                        },
                    );
                    new_count += 1;
                    if self.matched.len() > 200 {
                        self.matched.pop();
                    }
                }
            }
            self.add_debug_log(format!(
                "Matched {} IDs: {} new, {} already known",
                new_count + existing_count,
                new_count,
                existing_count
            ));
        }
    }

    pub fn set_export_output_path(&mut self, path: String) {
        self.export_output_path = normalize_path_string(&path);
    }

    pub fn set_export_target(&mut self, target: String) {
        self.export_target = match target.trim().to_ascii_lowercase().as_str() {
            "kicad" => "kicad".to_string(),
            _ => "altium".to_string(),
        };
    }

    pub fn set_export_mode(&mut self, mode: String) {
        self.export_mode = match mode.trim().to_ascii_lowercase().as_str() {
            "schlib" => "schlib".to_string(),
            "pcblib" => "pcblib".to_string(),
            "3d" => "3d".to_string(),
            _ => "full".to_string(),
        };
    }

    pub fn set_export_kicad_mode(&mut self, mode: String) {
        self.export_kicad_mode = match mode.trim().to_ascii_lowercase().as_str() {
            "symbol" => "symbol".to_string(),
            "footprint" => "footprint".to_string(),
            "3d" => "3d".to_string(),
            _ => "full".to_string(),
        };
    }

    pub fn set_export_merge(&mut self, merge: bool) {
        self.export_merge = merge;
        if !merge {
            self.export_append = false;
        }
    }

    pub fn set_export_append(&mut self, append: bool) {
        self.export_append = append;
        if append {
            self.export_merge = true;
        }
    }

    pub fn set_export_library_name(&mut self, library_name: String) {
        self.export_library_name = library_name;
    }

    pub fn set_export_parallel(&mut self, parallel: usize) {
        self.export_parallel = parallel.max(1);
    }

    pub fn set_export_continue_on_error(&mut self, continue_on_error: bool) {
        self.export_continue_on_error = continue_on_error;
    }

    pub fn set_export_lcsc_english(&mut self, lcsc_english: bool) {
        self.export_lcsc_english = lcsc_english;
    }

    pub fn set_export_force(&mut self, force: bool) {
        self.export_force = force;
    }

    pub fn set_export_libpkg(&mut self, enabled: bool) {
        self.export_libpkg = enabled;
    }

    pub fn set_export_libpkg_dir(&mut self, path: String) {
        self.export_libpkg_dir = normalize_path_string(path.trim());
    }

    pub fn set_export_libpkg_name(&mut self, name: String) {
        self.export_libpkg_name = name.trim().to_string();
    }

    pub fn set_export_libpkg_existing(&mut self, path: String) {
        self.export_libpkg_existing = normalize_path_string(path.trim());
    }

    pub fn delete_history(&mut self, index: usize) {
        if index < self.history.len() {
            self.history.remove(index);
        }
    }

    pub fn delete_matched(&mut self, index: usize) {
        if index < self.matched.len() {
            let removed = self.matched.remove(index);
            if self
                .latest_imported
                .as_deref()
                .is_some_and(|latest| latest.eq_ignore_ascii_case(removed.lcsc_id.trim()))
            {
                self.latest_imported = self.matched.first().map(|entry| entry.lcsc_id.clone());
            }
        }
    }

    /// Removes IDs that have finished exporting from the pending queue while
    /// keeping import history and the latest previewed component intact.
    pub fn remove_matched_ids(&mut self, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        self.matched.retain(|entry| {
            let entry_id = entry.lcsc_id.trim();
            !ids.iter()
                .any(|done| done.trim().eq_ignore_ascii_case(entry_id))
        });
    }

    pub fn clear_all(&mut self) {
        self.history.clear();
        self.matched.clear();
        self.latest_imported = None;
        self.match_debug_log.clear();
        self.export_last_result = None;
        self.export_running = false;
        self.export_progress = None;
    }

    /// Drops the import history, leaving the matched ids alone: the history is
    /// the log of what was imported, the matches are what the user keeps.
    pub fn clear_history(&mut self) {
        self.history.clear();
    }

    pub fn get_unique_ids(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        self.matched
            .iter()
            .filter_map(|entry| {
                let id = entry.lcsc_id.trim().to_ascii_uppercase();
                (!id.is_empty() && seen.insert(id.clone())).then_some(id)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{MatchedEntry, MonitorState, normalize_path_string};

    #[test]
    fn normalizes_windows_path_separators() {
        assert_eq!(
            normalize_path_string(r"C:\Users\Admin\Desktop\LcscSeekTools"),
            "C:/Users/Admin/Desktop/LcscSeekTools"
        );
    }

    #[test]
    fn unique_ids_normalize_duplicate_entries() {
        let mut state = MonitorState::new();
        state.matched = vec![
            MatchedEntry {
                lcsc_id: "C2040".to_string(),
                first_seen: String::new(),
                last_seen: String::new(),
                count: 1,
                source_text: String::new(),
            },
            MatchedEntry {
                lcsc_id: " c2040 ".to_string(),
                first_seen: String::new(),
                last_seen: String::new(),
                count: 1,
                source_text: String::new(),
            },
        ];

        assert_eq!(state.get_unique_ids(), vec!["C2040"]);
    }

    #[test]
    fn import_collects_every_id_in_the_pasted_text() {
        let mut state = MonitorState::new();

        assert!(
            state.import_text(
                "C2040, https://lcsc.com/product-detail/C2927505.html C2040".to_string()
            )
        );
        assert_eq!(state.get_unique_ids(), vec!["C2927505", "C2040"]);
        assert_eq!(state.history.len(), 1);
    }

    #[test]
    fn importing_the_same_id_again_counts_it_without_duplicating() {
        let mut state = MonitorState::new();

        state.import_text("C2040".to_string());
        state.import_text("C2040".to_string());

        assert_eq!(state.get_unique_ids(), vec!["C2040"]);
        assert_eq!(state.matched.len(), 1);
        assert_eq!(state.matched[0].count, 2);
    }

    #[test]
    fn the_latest_import_names_what_the_preview_shows() {
        let mut state = MonitorState::new();
        assert_eq!(state.latest_imported, None);

        state.import_text("C2040".to_string());
        assert_eq!(state.latest_imported.as_deref(), Some("C2040"));

        // A later import takes over, even when it repeats a known id.
        state.import_text("C4242 C2040".to_string());
        assert_eq!(state.latest_imported.as_deref(), Some("C4242"));
    }

    #[test]
    fn an_empty_import_changes_nothing() {
        let mut state = MonitorState::new();

        assert!(!state.import_text("   \n\t ".to_string()));
        assert!(state.matched.is_empty());
        assert!(state.history.is_empty());
    }

    #[test]
    fn clearing_empties_the_lists_and_a_new_import_is_captured() {
        let mut state = MonitorState::new();

        state.import_text("C2040".to_string());
        assert_eq!(state.get_unique_ids(), vec!["C2040"]);
        assert_eq!(state.history.len(), 1);

        state.clear_all();

        assert!(state.matched.is_empty(), "matched must be empty");
        assert!(state.history.is_empty(), "history must be empty");
        assert_eq!(state.latest_imported, None, "nothing is left to preview");

        assert!(state.import_text("C4242".to_string()));
        assert_eq!(state.get_unique_ids(), vec!["C4242"]);
        assert_eq!(state.history.len(), 1);
    }

    #[test]
    fn a_deleted_match_comes_back_only_when_imported_again() {
        let mut state = MonitorState::new();
        state.import_text("C2040\nC4242".to_string());
        let matched = |state: &MonitorState, id: &str| {
            state.get_unique_ids().iter().any(|matched| matched == id)
        };
        assert!(matched(&state, "C2040") && matched(&state, "C4242"));

        let index = state
            .matched
            .iter()
            .position(|entry| entry.lcsc_id == "C2040")
            .expect("C2040 was matched");
        state.delete_matched(index);

        assert!(!matched(&state, "C2040"), "the deleted id must stay gone");
        assert!(matched(&state, "C4242"));

        state.import_text("C2040".to_string());
        assert!(matched(&state, "C2040"));
    }

    #[test]
    fn clearing_the_history_leaves_the_matched_ids_alone() {
        let mut state = MonitorState::new();
        state.import_text("C2040".to_string());

        state.clear_history();

        assert!(state.history.is_empty());
        assert_eq!(state.get_unique_ids(), vec!["C2040"]);
    }

    #[test]
    fn removing_exported_ids_clears_only_finished_items() {
        let mut state = MonitorState::new();
        state.import_text("C194673\nC2040".to_string());

        state.remove_matched_ids(&["c194673".to_string()]);

        assert_eq!(state.get_unique_ids(), vec!["C2040"]);
        assert_eq!(state.latest_imported.as_deref(), Some("C194673"));
        assert_eq!(state.history.len(), 1);
    }

    #[test]
    fn deleting_latest_matched_updates_preview_target() {
        let mut state = MonitorState::new();
        state.import_text("C2040".to_string());
        state.import_text("C194673".to_string());
        assert_eq!(state.latest_imported.as_deref(), Some("C194673"));

        let index = state
            .matched
            .iter()
            .position(|entry| entry.lcsc_id == "C194673")
            .expect("C194673 was matched");
        state.delete_matched(index);
        assert_eq!(state.latest_imported.as_deref(), Some("C2040"));

        state.delete_matched(0);
        assert_eq!(state.latest_imported, None);
    }
}
