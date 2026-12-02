//! Altium integrated library packages (`.LibPkg`).
//!
//! A package is an INI-style project file that lists the source libraries it
//! owns. LcscSeekTools only ever deals with the two-document form the user asked for:
//! a `PCB.PcbLib` and a `SCH.SchLib` beside the package file. An existing
//! package may name its documents anything (and may keep them in subfolders),
//! so the documents are read out of the file rather than assumed.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{AppError, Result};
use crate::util::sanitize_filename;

/// The default package name, without its extension.
pub const DEFAULT_PACKAGE_NAME: &str = "立创器件库";
/// The two library file names a package LcscSeekTools creates always uses.
pub const PACKAGE_SCHLIB: &str = "SCH.SchLib";
pub const PACKAGE_PCBLIB: &str = "PCB.PcbLib";

#[derive(Debug, Clone)]
pub struct LibPkgPaths {
    /// The `.LibPkg` itself.
    pub package: PathBuf,
    pub schlib: PathBuf,
    pub pcblib: PathBuf,
    /// `true` when the package does not exist yet and has to be written.
    pub create: bool,
}

impl LibPkgPaths {
    /// The folder the package and its libraries live in.
    pub fn directory(&self) -> PathBuf {
        self.package
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    }
}

/// The folder a new package is placed in when the user leaves the field empty:
/// next to the executable, the way the old default output path worked.
pub fn default_directory() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Works out which package and which two libraries an export targets.
///
/// `existing` wins when it names a file: the user pointed at a package and the
/// export goes into the documents that package already lists. Otherwise the
/// package is `<directory>/<name>.LibPkg`; if that file is already there it is
/// treated as an existing package, so running the export twice keeps appending
/// to the same libraries instead of replacing the package.
pub fn resolve(directory: &str, name: &str, existing: &str) -> Result<LibPkgPaths> {
    let existing = existing.trim();
    if !existing.is_empty() {
        let package = PathBuf::from(existing);
        if !package.is_file() {
            return Err(AppError::Other(format!(
                "the .LibPkg file does not exist: {}",
                package.display()
            )));
        }
        return resolve_existing(&package);
    }

    let directory = {
        let trimmed = directory.trim();
        if trimmed.is_empty() {
            default_directory()
        } else {
            PathBuf::from(trimmed)
        }
    };
    let name = package_stem(name);
    let package = directory.join(format!("{name}.LibPkg"));
    if package.is_file() {
        return resolve_existing(&package);
    }

    Ok(LibPkgPaths {
        schlib: directory.join(PACKAGE_SCHLIB),
        pcblib: directory.join(PACKAGE_PCBLIB),
        package,
        create: true,
    })
}

/// Reads the two libraries a package names.
pub fn resolve_existing(package: &Path) -> Result<LibPkgPaths> {
    let text = read_package_text(package)?;
    let directory = package.parent().unwrap_or_else(|| Path::new("."));
    let documents = document_paths(&text);

    let schlib =
        pick_document(&documents, directory, "schlib", PACKAGE_SCHLIB).ok_or_else(|| {
            AppError::Other(format!(
                "the package {} does not list a .SchLib document",
                package.display()
            ))
        })?;
    let pcblib =
        pick_document(&documents, directory, "pcblib", PACKAGE_PCBLIB).ok_or_else(|| {
            AppError::Other(format!(
                "the package {} does not list a .PcbLib document",
                package.display()
            ))
        })?;

    Ok(LibPkgPaths {
        package: package.to_path_buf(),
        schlib,
        pcblib,
        create: false,
    })
}

/// Writes the package file that ties the two libraries together.
///
/// Only called for a package LcscSeekTools creates: an existing package is left exactly
/// as the user has it, because it may list documents LcscSeekTools knows nothing about.
pub fn write_package(paths: &LibPkgPaths) -> Result<()> {
    if !paths.create {
        return Ok(());
    }
    if let Some(parent) = paths.package.parent() {
        fs::create_dir_all(parent)?;
    }

    let schlib = file_name(&paths.schlib);
    let pcblib = file_name(&paths.pcblib);
    let text = format!(
        "\u{feff}[Design]\r\nVersion=1.0\r\nHierarchyMode=0\r\n\r\n\
         [Document1]\r\nDocumentPath={schlib}\r\n{document_keys}{}\r\n\r\n\
         [Document2]\r\nDocumentPath={pcblib}\r\n{document_keys}{}\r\n",
        document_unique_id(),
        document_unique_id(),
        document_keys = DOCUMENT_KEYS,
    );
    fs::write(&paths.package, text.as_bytes())?;
    Ok(())
}

/// The per-document keys Altium writes for a library document. They are copied
/// from a real package so the file opens without Altium having to repair it.
const DOCUMENT_KEYS: &str = "\
AnnotationEnabled=1\r\n\
AnnotateStartValue=1\r\n\
AnnotationIndexControlEnabled=0\r\n\
AnnotateSuffix=\r\n\
AnnotateScope=All\r\n\
AnnotateOrder=-1\r\n\
DoLibraryUpdate=1\r\n\
DoDatabaseUpdate=1\r\n\
ClassGenCCAutoEnabled=1\r\n\
ClassGenCCAutoRoomEnabled=1\r\n\
ClassGenNCAutoScope=None\r\n\
DItemRevisionGUID=\r\n\
GenerateClassCluster=0\r\n\
DocumentUniqueId=";

fn read_package_text(path: &Path) -> Result<String> {
    let bytes = fs::read(path)?;
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

/// Every `DocumentPath=` value in the file, in the order it appears.
fn document_paths(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let (key, value) = line.split_once('=')?;
            key.trim()
                .eq_ignore_ascii_case("DocumentPath")
                .then(|| value.trim().to_string())
        })
        .filter(|value| !value.is_empty())
        .collect()
}

/// The document with the wanted extension, preferring the conventional name.
fn pick_document(
    documents: &[String],
    directory: &Path,
    extension: &str,
    preferred: &str,
) -> Option<PathBuf> {
    let candidates: Vec<PathBuf> = documents
        .iter()
        .filter(|document| {
            Path::new(document)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
        })
        .map(|document| directory.join(document.replace('\\', "/")))
        .collect();

    candidates
        .iter()
        .find(|path| {
            path.file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case(preferred))
        })
        .or_else(|| candidates.first())
        .cloned()
}

/// The name the package file gets: the user's name with any `.LibPkg` they
/// typed removed, so `foo.LibPkg` does not become `foo.LibPkg.LibPkg`.
fn package_stem(name: &str) -> String {
    let trimmed = name.trim();
    let without_extension = trimmed
        .strip_suffix(".LibPkg")
        .or_else(|| trimmed.strip_suffix(".libpkg"))
        .unwrap_or(trimmed)
        .trim();
    if without_extension.is_empty() {
        DEFAULT_PACKAGE_NAME.to_string()
    } else {
        sanitize_filename(without_extension)
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Altium's document ids are eight upper-case letters; any unique value works,
/// so one is derived from the clock instead of pulling in a random generator.
fn document_unique_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    let mut state = seed | 1;
    (0..8)
        .map(|_| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (b'A' + ((state >> 33) % 26) as u8) as char
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\u{feff}[Design]\r\nVersion=1.0\r\nHierarchyMode=0\r\n\r\n\
        [Document1]\r\nDocumentPath=PCBLIB\\FPC.PcbLib\r\nAnnotationEnabled=1\r\n\r\n\
        [Document2]\r\nDocumentPath=SCHLIB\\Main.SchLib\r\nAnnotationEnabled=1\r\n";

    #[test]
    fn reads_the_documents_a_package_lists() {
        assert_eq!(
            document_paths(SAMPLE),
            vec!["PCBLIB\\FPC.PcbLib", "SCHLIB\\Main.SchLib"]
        );
    }

    #[test]
    fn picks_the_schematic_and_the_footprint_library() {
        let documents = document_paths(SAMPLE);
        let directory = Path::new("D:/libs");
        assert_eq!(
            pick_document(&documents, directory, "schlib", PACKAGE_SCHLIB).unwrap(),
            PathBuf::from("D:/libs/SCHLIB/Main.SchLib")
        );
        assert_eq!(
            pick_document(&documents, directory, "pcblib", PACKAGE_PCBLIB).unwrap(),
            PathBuf::from("D:/libs/PCBLIB/FPC.PcbLib")
        );
    }

    #[test]
    fn prefers_the_conventional_names_when_several_fit() {
        let documents = vec![
            "Other.PcbLib".to_string(),
            "PCB.PcbLib".to_string(),
            "A.SchLib".to_string(),
            "SCH.SchLib".to_string(),
        ];
        let directory = Path::new("D:/libs");
        assert_eq!(
            pick_document(&documents, directory, "pcblib", PACKAGE_PCBLIB).unwrap(),
            PathBuf::from("D:/libs/PCB.PcbLib")
        );
        assert_eq!(
            pick_document(&documents, directory, "schlib", PACKAGE_SCHLIB).unwrap(),
            PathBuf::from("D:/libs/SCH.SchLib")
        );
    }

    #[test]
    fn a_new_package_uses_the_two_conventional_names() {
        let directory = std::env::temp_dir().join("lcscseektools-libpkg-test-new");
        let paths = resolve(directory.to_str().unwrap(), "立创器件库", "").unwrap();
        assert!(paths.create);
        assert_eq!(paths.schlib.file_name().unwrap(), PACKAGE_SCHLIB);
        assert_eq!(paths.pcblib.file_name().unwrap(), PACKAGE_PCBLIB);
        assert_eq!(paths.package.file_name().unwrap(), "立创器件库.LibPkg");
    }

    #[test]
    fn a_name_that_already_has_the_extension_is_not_doubled() {
        assert_eq!(package_stem("MyLib.LibPkg"), "MyLib");
        assert_eq!(package_stem("  "), DEFAULT_PACKAGE_NAME);
    }

    #[test]
    fn a_written_package_lists_the_two_libraries() {
        let directory =
            std::env::temp_dir().join(format!("lcscseektools-libpkg-write-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let paths = LibPkgPaths {
            package: directory.join("Test.LibPkg"),
            schlib: directory.join(PACKAGE_SCHLIB),
            pcblib: directory.join(PACKAGE_PCBLIB),
            create: true,
        };

        write_package(&paths).unwrap();

        let text = fs::read_to_string(&paths.package).unwrap();
        assert!(text.contains("DocumentPath=SCH.SchLib"));
        assert!(text.contains("DocumentPath=PCB.PcbLib"));

        // Reading the file back has to land on the same two libraries, which is
        // what the next export into this package relies on.
        let resolved = resolve_existing(&paths.package).unwrap();
        assert_eq!(resolved.schlib.file_name().unwrap(), PACKAGE_SCHLIB);
        assert_eq!(resolved.pcblib.file_name().unwrap(), PACKAGE_PCBLIB);
        assert!(!resolved.create);

        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn an_existing_package_resolves_the_files_it_names() {
        let directory =
            std::env::temp_dir().join(format!("lcscseektools-libpkg-read-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let package = directory.join("Existing.LibPkg");
        fs::write(&package, SAMPLE).unwrap();

        let resolved = resolve_existing(&package).unwrap();

        assert_eq!(
            resolved.schlib,
            directory.join("SCHLIB").join("Main.SchLib")
        );
        assert_eq!(resolved.pcblib, directory.join("PCBLIB").join("FPC.PcbLib"));

        let _ = fs::remove_dir_all(&directory);
    }
}
