//! Telling whether a folder lies inside a `OneDrive` or Dropbox folder (Q22), so a client can warn
//! before a sync tool touches the files of a workspace kept there.
//!
//! The answer is advisory: nothing in the core refuses to open or write because of it. The check
//! reads the environment and at most two files, `Dropbox\info.json` under the directories that
//! `APPDATA` and `LOCALAPPDATA` name. It writes nothing, creates nothing and never fails: a
//! variable that is missing, empty or not an absolute path, and a file that is missing,
//! unreadable, larger than 1 MiB or malformed, all mean "not detected".
//!
//! What it relies on, as assumptions about the sync tools rather than checked facts:
//!
//! - The `OneDrive` client names its folders in the `OneDrive`, `OneDriveConsumer` and
//!   `OneDriveCommercial` variables.
//! - Dropbox's `info.json` is a UTF-8 JSON object whose `personal` and `business` members are
//!   objects with the Dropbox folder in a string member `path`. Both members are read, so a file
//!   with two accounts reports whichever folder the checked folder is in.
//!
//! Paths are compared on their text, not on the disk: nothing is canonicalized, so a junction or
//! symbolic link into a synced folder, and an 8.3 short name, are not recognized, and neither the
//! folder nor the root has to exist. A relative folder or root is never matched (it would depend
//! on the working directory), and a root that is only a drive, a share or `/` is ignored.
//!
//! On Windows the comparison follows Windows conventions: both `\` and `/` separate components,
//! a `\\?\` prefix is dropped, `.` and `..` are resolved in the text, and components are
//! compared case-insensitively. Windows ignores the periods and spaces a component ends with
//! (`OneDrive.` is `OneDrive`), so they are dropped, except from a `\\?\` path, which Windows
//! takes as it is. A path that is not valid Unicode is not matched. On other
//! platforms the paths are compared as `std::path` splits them, case-sensitively; the variables
//! are the same, so nothing is found unless they are set there.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const ONE_DRIVE_VARS: [&str; 3] = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"];
const DROPBOX_CONFIG_DIR_VARS: [&str; 2] = ["APPDATA", "LOCALAPPDATA"];
const DROPBOX_ACCOUNTS: [&str; 2] = ["personal", "business"];
const INFO_JSON_MAX_BYTES: usize = 1 << 20;

/// The sync tools whose folders are recognized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum SyncProvider {
    OneDrive,
    Dropbox,
}

/// The synced folder a checked folder lies in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SyncedFolder {
    pub provider: SyncProvider,
    /// The synced folder, as the environment variable or `info.json` gave it.
    pub root: PathBuf,
}

/// The synced folder `dir` lies in (or is), read from the process environment; see the module
/// documentation for what is read and how paths are compared.
#[must_use]
pub fn synced_folder_hazard(dir: &Path) -> Option<SyncedFolder> {
    synced_folder_hazard_with(dir, |name| std::env::var_os(name))
}

/// [`synced_folder_hazard`] for the environment `var` reads, so the check can be run without
/// changing the process's own environment.
#[must_use]
pub fn synced_folder_hazard_with(
    dir: &Path,
    var: impl Fn(&str) -> Option<OsString>,
) -> Option<SyncedFolder> {
    find(dir, &var, cfg!(windows))
}

fn find(
    dir: &Path,
    var: &impl Fn(&str) -> Option<OsString>,
    windows: bool,
) -> Option<SyncedFolder> {
    let dir = normalize(dir, windows)?;
    let in_root = |provider, root: PathBuf| {
        root_contains(&root, &dir, windows).then_some(SyncedFolder { provider, root })
    };
    for name in ONE_DRIVE_VARS {
        if let Some(found) =
            non_empty(var, name).and_then(|root| in_root(SyncProvider::OneDrive, root.into()))
        {
            return Some(found);
        }
    }
    dropbox_roots(var)
        .into_iter()
        .find_map(|root| in_root(SyncProvider::Dropbox, root))
}

fn non_empty(var: &impl Fn(&str) -> Option<OsString>, name: &str) -> Option<OsString> {
    var(name).filter(|value| !value.is_empty())
}

fn dropbox_roots(var: &impl Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for name in DROPBOX_CONFIG_DIR_VARS {
        let Some(base) = non_empty(var, name)
            .map(PathBuf::from)
            .filter(|base| base.is_absolute())
        else {
            continue;
        };
        if let Some(bytes) = read_limited(&base.join("Dropbox").join("info.json")) {
            roots.extend(parse_info(&bytes));
        }
    }
    roots
}

fn read_limited(path: &Path) -> Option<Vec<u8>> {
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(INFO_JSON_MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= INFO_JSON_MAX_BYTES).then_some(bytes)
}

fn parse_info(bytes: &[u8]) -> Vec<PathBuf> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let Ok(info) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return Vec::new();
    };
    DROPBOX_ACCOUNTS
        .iter()
        .filter_map(|account| info.get(account)?.get("path")?.as_str())
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// An absolute path split into components that compare equal when the paths name the same
/// place: `prefix_len` leading parts are the drive, share or root, the rest are folder names.
struct Components {
    prefix_len: usize,
    parts: Vec<OsString>,
}

fn root_contains(root: &Path, dir: &Components, windows: bool) -> bool {
    normalize(root, windows).is_some_and(|root| {
        root.parts.len() > root.prefix_len && dir.parts.starts_with(&root.parts)
    })
}

fn normalize(path: &Path, windows: bool) -> Option<Components> {
    if windows {
        normalize_windows(path.to_str()?)
    } else {
        normalize_native(path)
    }
}

fn normalize_windows(text: &str) -> Option<Components> {
    let verbatim = text.starts_with(r"\\?\");
    let text = strip_device_prefix(text);
    let is_separator = |c: char| c == '\\' || c == '/';
    let mut chars = text.chars();
    let (first, second, third) = (chars.next(), chars.next(), chars.next());

    let (mut parts, rest): (Vec<String>, Vec<&str>) = if first
        .zip(second)
        .is_some_and(|(a, b)| is_separator(a) && is_separator(b))
    {
        let names: Vec<&str> = text
            .split(is_separator)
            .filter(|name| !name.is_empty())
            .collect();
        let [server, share, rest @ ..] = names.as_slice() else {
            return None;
        };
        (
            vec![
                "\\\\".to_owned(),
                server.to_lowercase(),
                share.to_lowercase(),
            ],
            rest.to_vec(),
        )
    } else if first.is_some_and(|c| c.is_ascii_alphabetic())
        && second == Some(':')
        && third.is_some_and(is_separator)
    {
        let drive = format!("{}:", first?.to_ascii_lowercase());
        (vec![drive], text[3..].split(is_separator).collect())
    } else {
        return None;
    };
    let prefix_len = parts.len();

    for name in rest {
        match name {
            "" | "." => {}
            ".." => {
                if parts.len() > prefix_len {
                    parts.pop();
                }
            }
            name => {
                let name = if verbatim {
                    name
                } else {
                    name.trim_end_matches(['.', ' '])
                };
                if !name.is_empty() {
                    parts.push(name.to_lowercase());
                }
            }
        }
    }
    Some(Components {
        prefix_len,
        parts: parts.into_iter().map(OsString::from).collect(),
    })
}

fn strip_device_prefix(text: &str) -> String {
    const UNC: &str = r"\\?\UNC\";
    if text
        .get(..UNC.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(UNC))
    {
        return format!(r"\\{}", &text[UNC.len()..]);
    }
    text.strip_prefix(r"\\?\")
        .or_else(|| text.strip_prefix(r"\\.\"))
        .unwrap_or(text)
        .to_owned()
}

fn normalize_native(path: &Path) -> Option<Components> {
    use std::path::Component;

    if !path.is_absolute() {
        return None;
    }
    let mut parts: Vec<OsString> = Vec::new();
    let mut prefix_len = 0;
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => {
                parts.push(component.as_os_str().to_owned());
                prefix_len += 1;
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if parts.len() > prefix_len {
                    parts.pop();
                }
            }
            Component::Normal(name) => parts.push(name.to_owned()),
        }
    }
    Some(Components { prefix_len, parts })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inside(dir: &str, root: &str) -> bool {
        normalize(Path::new(dir), true)
            .is_some_and(|dir| root_contains(Path::new(root), &dir, true))
    }

    #[test]
    fn windows_paths_compare_by_component() {
        assert!(inside(
            r"C:\Users\someone\OneDrive\Keel",
            r"C:\Users\someone\OneDrive"
        ));
        assert!(inside(
            r"C:\Users\someone\OneDrive",
            r"C:\Users\someone\OneDrive"
        ));
        assert!(!inside(
            r"C:\Users\someone\OneDriveX\Keel",
            r"C:\Users\someone\OneDrive"
        ));
        assert!(!inside(r"C:\Users\someone", r"C:\Users\someone\OneDrive"));
        assert!(!inside(
            r"D:\Users\someone\OneDrive\Keel",
            r"C:\Users\someone\OneDrive"
        ));
    }

    #[test]
    fn windows_paths_ignore_case_separator_style_and_trailing_separators() {
        assert!(inside(
            r"c:\USERS\Someone\onedrive\Keel\",
            r"C:\Users\someone\OneDrive"
        ));
        assert!(inside(
            "C:/Users/someone/OneDrive/Keel",
            r"C:\Users\someone\OneDrive\"
        ));
        assert!(inside(
            r"C:\Users\someone\OneDrive\\Keel",
            "C:/Users/someone/OneDrive//"
        ));
    }

    #[test]
    fn windows_paths_drop_the_verbatim_prefix() {
        assert!(inside(
            r"\\?\C:\Users\someone\OneDrive\Keel",
            r"C:\Users\someone\OneDrive"
        ));
        assert!(inside(
            r"C:\Users\someone\OneDrive\Keel",
            r"\\?\c:\Users\someone\OneDrive"
        ));
        assert!(inside(r"\\?\UNC\srv\share\Sync\Keel", r"\\SRV\Share\sync"));
        assert!(!inside(
            r"\\?\Volume{1234}\Sync\Keel",
            r"\\?\Volume{1234}\Sync"
        ));
    }

    #[test]
    fn windows_paths_ignore_the_periods_and_spaces_a_component_ends_with() {
        assert!(inside(
            r"C:\Users\someone\OneDrive.\Keel",
            r"C:\Users\someone\OneDrive"
        ));
        assert!(inside(
            r"C:\Users\someone\OneDrive\Keel",
            r"C:\Users\someone\OneDrive. "
        ));
        assert!(inside(
            r"C:\Users\someone\OneDrive...\Keel. \",
            r"C:\Users\someone\onedrive"
        ));
        assert!(!inside(
            r"C:\Users\someone\OneDrive.x\Keel",
            r"C:\Users\someone\OneDrive"
        ));
    }

    #[test]
    fn verbatim_windows_paths_keep_the_periods_and_spaces_a_component_ends_with() {
        // `\\?\` paths reach the file system as they are: `OneDrive.` is another folder than
        // `OneDrive`.
        assert!(!inside(
            r"\\?\C:\Users\someone\OneDrive.\Keel",
            r"C:\Users\someone\OneDrive"
        ));
        assert!(!inside(
            r"C:\Users\someone\OneDrive\Keel",
            r"\\?\C:\Users\someone\OneDrive."
        ));
        assert!(inside(
            r"\\?\C:\Users\someone\OneDrive.\Keel",
            r"\\?\C:\Users\someone\OneDrive."
        ));
        assert!(!inside(
            r"\\?\UNC\srv\share\Sync.\Keel",
            r"\\srv\share\Sync"
        ));
    }

    #[test]
    fn windows_paths_resolve_dot_components_in_the_text() {
        assert!(inside(
            r"C:\Users\someone\OneDrive\a\..\Keel",
            r"C:\Users\someone\OneDrive"
        ));
        assert!(!inside(
            r"C:\Users\someone\OneDrive\..\Keel",
            r"C:\Users\someone\OneDrive"
        ));
        assert!(inside(
            r"C:\Users\someone\.\OneDrive\.\Keel",
            r"C:\Users\someone\OneDrive"
        ));
        assert!(!inside(r"C:\..\..\Keel", r"C:\Users\someone\OneDrive"));
    }

    #[test]
    fn windows_unc_paths_need_a_server_and_a_share() {
        assert!(inside(r"\\srv\share\Sync\Keel", r"\\srv\share\Sync"));
        assert!(!inside(r"\\srv\other\Sync\Keel", r"\\srv\share\Sync"));
        assert!(!inside(r"\\srv\share\Sync\Keel", r"\\srv\share"));
        assert!(normalize(Path::new(r"\\srv"), true).is_none());
        assert!(normalize(Path::new(r"\\"), true).is_none());
    }

    #[test]
    fn windows_relative_and_drive_relative_paths_never_match() {
        for path in [
            r"OneDrive\Keel",
            r"\OneDrive\Keel",
            r"C:OneDrive\Keel",
            "C:",
            "",
            ".",
        ] {
            assert!(normalize(Path::new(path), true).is_none(), "{path:?}");
        }
        assert!(!inside(r"C:\Users\someone\OneDrive\Keel", r"OneDrive"));
        assert!(!inside(r"C:\Users\someone\OneDrive\Keel", r"C:OneDrive"));
    }

    #[test]
    fn a_root_that_is_only_a_drive_or_share_names_nothing() {
        assert!(!inside(r"C:\Users\someone\Keel", r"C:\"));
        assert!(!inside(r"C:\Users\someone\Keel", "C:/"));
        assert!(!inside(r"\\srv\share\Keel", r"\\srv\share\"));
    }

    #[test]
    fn windows_mode_finds_a_one_drive_variable_whatever_the_host() {
        let var = |name: &str| {
            (name == "OneDriveCommercial")
                .then(|| OsString::from(r"C:\Users\someone\OneDrive - Contoso"))
        };
        let dir = Path::new(r"c:\users\someone\onedrive - contoso\AppData\Roaming\Keel");
        let found = find(dir, &var, true).unwrap();
        assert_eq!(found.provider, SyncProvider::OneDrive);
        assert_eq!(
            found.root,
            Path::new(r"C:\Users\someone\OneDrive - Contoso")
        );
        assert!(find(Path::new(r"C:\Users\someone\Documents\Keel"), &var, true).is_none());
    }

    #[test]
    fn info_json_with_two_accounts_yields_both_folders() {
        let info = br#"{"personal":{"path":"C:\\Users\\someone\\Dropbox","host":1},"business":{"path":"C:\\Users\\someone\\Dropbox (Work)"}}"#;
        assert_eq!(
            parse_info(info),
            [
                PathBuf::from(r"C:\Users\someone\Dropbox"),
                PathBuf::from(r"C:\Users\someone\Dropbox (Work)")
            ]
        );
    }

    #[test]
    fn info_json_with_a_bom_is_read_and_unexpected_shapes_yield_nothing() {
        let mut with_bom = b"\xEF\xBB\xBF".to_vec();
        with_bom.extend_from_slice(br#"{"personal":{"path":"/home/someone/Dropbox"}}"#);
        assert_eq!(
            parse_info(&with_bom),
            [PathBuf::from("/home/someone/Dropbox")]
        );
        for bad in [
            &b""[..],
            b"not json",
            b"[]",
            b"null",
            br#"{"personal":"C:\\Dropbox"}"#,
            br#"{"personal":{"path":7}}"#,
            br#"{"personal":{"path":""}}"#,
            br#"{"personal":{}}"#,
            b"\xFF\xFE{\0}\0",
        ] {
            assert!(parse_info(bad).is_empty(), "{bad:?}");
        }
    }

    #[test]
    fn deeply_nested_json_is_rejected_without_a_panic() {
        let nested = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
        assert_eq!(parse_info(nested.as_bytes()), Vec::<PathBuf>::new());
    }

    #[cfg(unix)]
    #[test]
    fn native_paths_compare_by_component_and_case_sensitively() {
        let native = |dir: &str, root: &str| {
            normalize(Path::new(dir), false)
                .is_some_and(|dir| root_contains(Path::new(root), &dir, false))
        };
        assert!(native("/srv/OneDrive/Keel", "/srv/OneDrive"));
        assert!(native("/srv/OneDrive/Keel/", "/srv/OneDrive/"));
        assert!(native("/srv/OneDrive/a/../Keel", "/srv/OneDrive"));
        assert!(!native("/srv/OneDrive/../Keel", "/srv/OneDrive"));
        assert!(!native("/srv/OneDriveX/Keel", "/srv/OneDrive"));
        assert!(!native("/srv/onedrive/Keel", "/srv/OneDrive"));
        assert!(!native("/srv/OneDrive/Keel", "/"));
        assert!(!native("srv/OneDrive/Keel", "srv/OneDrive"));
        assert!(native(r"/srv/a\b/Keel", r"/srv/a\b"));
        assert!(!native(r"/srv/a\b/Keel", "/srv/a"));
    }

    #[cfg(unix)]
    #[test]
    fn a_path_that_is_not_unicode_is_compared_as_bytes_on_unix() {
        use std::os::unix::ffi::OsStrExt;

        let odd = Path::new(std::ffi::OsStr::from_bytes(b"/srv/OneDrive/\xFFKeel"));
        let var = |name: &str| (name == "OneDrive").then(|| OsString::from("/srv/OneDrive"));
        assert!(find(odd, &var, false).is_some());
        assert!(find(odd, &var, true).is_none());
    }
}
