//! Detecting a data folder inside a `OneDrive` or Dropbox folder. Every environment is a made-up
//! one handed to `synced_folder_hazard_with`, and every folder and `info.json` is in a
//! temporary directory: nothing reads the real environment, the real Dropbox configuration or
//! the real data folder.
//!
//! Case differences count on Windows only, as the function documents; the tests that depend on
//! it say which way each platform must answer. The comparison logic itself, with Windows paths
//! as text, is also checked on every platform by the unit tests in `src/hazard.rs`.

mod common;

mod hazard {
    use std::collections::BTreeMap;
    use std::ffi::OsString;
    use std::fs;
    use std::path::{Path, PathBuf};

    use keel_core::{
        SyncProvider, SyncedFolder, default_data_dir_with, synced_folder_hazard,
        synced_folder_hazard_with,
    };

    use crate::common::TempDir;

    fn env(pairs: &[(&str, &Path)]) -> impl Fn(&str) -> Option<OsString> {
        let vars: BTreeMap<String, OsString> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.as_os_str().to_owned()))
            .collect();
        move |name| vars.get(name).cloned()
    }

    fn hazard(dir: &Path, pairs: &[(&str, &Path)]) -> Option<SyncedFolder> {
        synced_folder_hazard_with(dir, env(pairs))
    }

    #[allow(clippy::unnecessary_wraps)] // reads as the `Option` that `hazard` returns
    fn one_drive(root: &Path) -> Option<SyncedFolder> {
        Some(SyncedFolder {
            provider: SyncProvider::OneDrive,
            root: root.to_owned(),
        })
    }

    #[allow(clippy::unnecessary_wraps)] // reads as the `Option` that `hazard` returns
    fn dropbox(root: &Path) -> Option<SyncedFolder> {
        Some(SyncedFolder {
            provider: SyncProvider::Dropbox,
            root: root.to_owned(),
        })
    }

    /// Writes `<base>/Dropbox/info.json` and returns `base`.
    fn write_info(tmp: &TempDir, base: &str, content: &[u8]) -> PathBuf {
        let base = tmp.path(base);
        fs::create_dir_all(base.join("Dropbox")).unwrap();
        fs::write(base.join("Dropbox").join("info.json"), content).unwrap();
        base
    }

    fn info_for(accounts: &[(&str, &Path)]) -> Vec<u8> {
        let mut info = serde_json::Map::new();
        for (account, path) in accounts {
            info.insert(
                (*account).to_owned(),
                serde_json::json!({ "path": path.to_str().unwrap(), "host": 1234 }),
            );
        }
        serde_json::to_vec(&info).unwrap()
    }

    #[test]
    fn the_function_is_exported_from_the_crate_root() {
        // Not called: it reads the real environment.
        let _: fn(&Path) -> Option<SyncedFolder> = synced_folder_hazard;
    }

    #[test]
    fn inside_a_one_drive_personal_root() {
        let tmp = TempDir::new();
        let root = tmp.path("OneDrive");
        let dir = root.join("Documents").join("Keel");
        for name in ["OneDrive", "OneDriveConsumer"] {
            assert_eq!(hazard(&dir, &[(name, &root)]), one_drive(&root), "{name}");
        }
    }

    #[test]
    fn inside_a_one_drive_business_root() {
        let tmp = TempDir::new();
        let root = tmp.path("OneDrive - Contoso");
        let dir = root.join("Keel");
        assert_eq!(
            hazard(&dir, &[("OneDriveCommercial", &root)]),
            one_drive(&root)
        );
    }

    #[test]
    fn the_matching_one_drive_root_is_reported_among_several() {
        let tmp = TempDir::new();
        let (personal, business) = (tmp.path("OneDrive"), tmp.path("OneDrive - Contoso"));
        let dir = business.join("Keel");
        let vars = [("OneDrive", &personal), ("OneDriveCommercial", &business)];
        let vars: Vec<(&str, &Path)> = vars.iter().map(|(n, p)| (*n, p.as_path())).collect();
        assert_eq!(hazard(&dir, &vars), one_drive(&business));
    }

    #[test]
    fn the_root_itself_and_a_trailing_separator_are_inside() {
        let tmp = TempDir::new();
        let root = tmp.path("OneDrive");
        assert_eq!(hazard(&root, &[("OneDrive", &root)]), one_drive(&root));
        let mut slash = root.join("Keel").into_os_string();
        slash.push(std::path::MAIN_SEPARATOR_STR);
        assert_eq!(
            hazard(Path::new(&slash), &[("OneDrive", &root)]),
            one_drive(&root)
        );
    }

    #[test]
    fn dot_components_are_resolved_in_the_text() {
        let tmp = TempDir::new();
        let root = tmp.path("OneDrive");
        let vars = [("OneDrive", root.as_path())];
        let through = root.join("a").join("..").join("Keel");
        assert_eq!(hazard(&through, &vars), one_drive(&root));
        let out = root.join("..").join("Elsewhere").join("Keel");
        assert_eq!(hazard(&out, &vars), None);
    }

    #[test]
    fn a_sibling_that_shares_a_name_prefix_is_not_inside() {
        let tmp = TempDir::new();
        let root = tmp.path("OneDrive");
        for sibling in ["OneDriveX", "OneDrive2", "OneDrive - Contoso"] {
            let dir = tmp.path(sibling).join("Keel");
            assert_eq!(hazard(&dir, &[("OneDrive", &root)]), None, "{sibling}");
        }
        assert_eq!(hazard(&tmp.path("Keel"), &[("OneDrive", &root)]), None);
    }

    #[test]
    fn a_different_case_is_inside_on_windows_only() {
        let tmp = TempDir::new();
        let root = tmp.path("OneDrive");
        let dir = tmp.path("ONEDRIVE").join("Keel");
        let found = hazard(&dir, &[("OneDrive", &root)]);
        if cfg!(windows) {
            assert_eq!(found, one_drive(&root));
        } else {
            assert_eq!(found, None);
        }
    }

    #[test]
    fn no_variables_set_detects_nothing() {
        let tmp = TempDir::new();
        let dir = tmp.path("OneDrive").join("Keel");
        assert_eq!(hazard(&dir, &[]), None);
    }

    #[test]
    fn empty_and_relative_variables_and_a_relative_folder_detect_nothing() {
        let tmp = TempDir::new();
        let root = tmp.path("OneDrive");
        let dir = root.join("Keel");
        for value in ["", "OneDrive", "."] {
            let value = PathBuf::from(value);
            assert_eq!(hazard(&dir, &[("OneDrive", &value)]), None, "{value:?}");
        }
        assert_eq!(
            hazard(
                Path::new("OneDrive/Keel"),
                &[("OneDrive", Path::new("OneDrive"))]
            ),
            None
        );
        assert_eq!(hazard(Path::new(""), &[("OneDrive", &root)]), None);
    }

    #[test]
    fn a_root_that_is_only_a_filesystem_root_detects_nothing() {
        let tmp = TempDir::new();
        let dir = tmp.path("Keel");
        let fs_root = dir.ancestors().last().unwrap().to_owned();
        assert_eq!(hazard(&dir, &[("OneDrive", &fs_root)]), None);
    }

    #[test]
    fn inside_the_dropbox_folder_from_info_json() {
        let tmp = TempDir::new();
        let folder = tmp.path("Dropbox");
        let appdata = write_info(&tmp, "appdata", &info_for(&[("personal", &folder)]));
        let dir = folder.join("Keel");
        assert_eq!(hazard(&dir, &[("APPDATA", &appdata)]), dropbox(&folder));
        assert_eq!(hazard(&tmp.path("Keel"), &[("APPDATA", &appdata)]), None);
    }

    #[test]
    fn info_json_is_also_read_under_local_app_data() {
        let tmp = TempDir::new();
        let folder = tmp.path("Dropbox");
        let local = write_info(&tmp, "local", &info_for(&[("personal", &folder)]));
        let dir = folder.join("Keel");
        assert_eq!(hazard(&dir, &[("LOCALAPPDATA", &local)]), dropbox(&folder));
    }

    #[test]
    fn info_json_with_two_accounts_matches_either() {
        let tmp = TempDir::new();
        let (personal, business) = (tmp.path("Dropbox"), tmp.path("Dropbox (Work)"));
        let content = info_for(&[("personal", &personal), ("business", &business)]);
        let appdata = write_info(&tmp, "appdata", &content);
        let vars = [("APPDATA", appdata.as_path())];
        assert_eq!(hazard(&personal.join("Keel"), &vars), dropbox(&personal));
        assert_eq!(hazard(&business.join("Keel"), &vars), dropbox(&business));
        assert_eq!(hazard(&tmp.path("Dropbox2").join("Keel"), &vars), None);
    }

    #[test]
    fn info_json_with_a_byte_order_mark_is_read() {
        let tmp = TempDir::new();
        let folder = tmp.path("Dropbox");
        let mut content = b"\xEF\xBB\xBF".to_vec();
        content.extend(info_for(&[("personal", &folder)]));
        let appdata = write_info(&tmp, "appdata", &content);
        assert_eq!(
            hazard(&folder.join("Keel"), &[("APPDATA", &appdata)]),
            dropbox(&folder)
        );
    }

    #[test]
    fn a_malformed_info_json_detects_nothing() {
        let tmp = TempDir::new();
        let folder = tmp.path("Dropbox");
        let dir = folder.join("Keel");
        let valid = String::from_utf8(info_for(&[("personal", &folder)])).unwrap();
        let cut = valid[..valid.len() / 2].to_owned();
        let cases: [(&str, &[u8]); 8] = [
            ("empty", b""),
            ("not json", b"personal = Dropbox"),
            ("truncated", cut.as_bytes()),
            ("not UTF-8", b"\xFF\xFE{\0}\0"),
            ("array", b"[]"),
            ("account is a string", br#"{"personal":"Dropbox"}"#),
            ("path is a number", br#"{"personal":{"path":7}}"#),
            ("path is empty", br#"{"personal":{"path":""}}"#),
        ];
        for (name, content) in cases {
            let appdata = write_info(
                &tmp,
                &format!("appdata-{}", name.replace(' ', "-")),
                content,
            );
            assert_eq!(hazard(&dir, &[("APPDATA", &appdata)]), None, "{name}");
        }
    }

    #[test]
    fn an_info_json_over_the_size_limit_detects_nothing() {
        let tmp = TempDir::new();
        let folder = tmp.path("Dropbox");
        let mut content = info_for(&[("personal", &folder)]);
        content.truncate(content.len() - 1);
        content.extend(vec![b' '; 2 * 1024 * 1024]);
        content.push(b'}');
        let appdata = write_info(&tmp, "appdata", &content);
        assert_eq!(hazard(&folder.join("Keel"), &[("APPDATA", &appdata)]), None);
    }

    #[test]
    fn an_info_json_that_is_not_a_regular_file_detects_nothing() {
        let tmp = TempDir::new();
        let folder = tmp.path("Dropbox");
        // A directory where the file belongs: it is not a regular file, so it is never opened.
        let appdata = tmp.path("appdata");
        fs::create_dir_all(appdata.join("Dropbox").join("info.json")).unwrap();
        assert_eq!(hazard(&folder.join("Keel"), &[("APPDATA", &appdata)]), None);
        // A file where the Dropbox directory belongs, and no Dropbox directory at all.
        let blocked = tmp.path("blocked");
        fs::create_dir_all(&blocked).unwrap();
        fs::write(blocked.join("Dropbox"), b"x").unwrap();
        assert_eq!(hazard(&folder.join("Keel"), &[("APPDATA", &blocked)]), None);
        assert_eq!(
            hazard(&folder.join("Keel"), &[("APPDATA", &tmp.path("missing"))]),
            None
        );
    }

    /// `info.json` exists as a regular file and names a folder that contains the checked one, so
    /// a read that succeeded would report a detection; the file is made impossible to open.
    #[test]
    fn an_info_json_that_cannot_be_opened_detects_nothing() {
        let tmp = TempDir::new();
        let folder = tmp.path("Dropbox");
        let appdata = write_info(&tmp, "appdata", &info_for(&[("personal", &folder)]));
        let info = appdata.join("Dropbox").join("info.json");
        let dir = folder.join("Keel");
        assert_eq!(hazard(&dir, &[("APPDATA", &appdata)]), dropbox(&folder));

        #[cfg(windows)]
        let _held = {
            use std::os::windows::fs::OpenOptionsExt;
            // Share mode 0: nobody else may open the file while this handle lives.
            fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&info)
                .unwrap()
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&info, fs::Permissions::from_mode(0o000)).unwrap();
        }

        assert!(fs::metadata(&info).unwrap().is_file());
        if fs::File::open(&info).is_ok() {
            // Only a process that ignores file modes (a superuser) gets here, and then the file
            // cannot be made unreadable, so there is nothing to test.
            eprintln!("skipped: the file can be opened despite its mode");
            return;
        }
        assert_eq!(hazard(&dir, &[("APPDATA", &appdata)]), None);
    }

    #[test]
    fn a_relative_config_directory_is_not_read() {
        let tmp = TempDir::new();
        let folder = tmp.path("Dropbox");
        let appdata = write_info(&tmp, "appdata", &info_for(&[("personal", &folder)]));
        let cwd = std::env::current_dir().unwrap();
        let (from, to): (Vec<_>, Vec<_>) =
            (cwd.components().collect(), appdata.components().collect());
        if from[0] != to[0] {
            // Another drive: no relative path leads there.
            return;
        }
        let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
        let mut relative = PathBuf::new();
        relative.extend(std::iter::repeat_n("..", from.len() - common));
        relative.extend(to[common..].iter().map(|part| part.as_os_str()));
        assert!(relative.join("Dropbox").join("info.json").is_file());
        assert_eq!(
            hazard(&folder.join("Keel"), &[("APPDATA", &relative)]),
            None
        );
        assert_eq!(
            hazard(&folder.join("Keel"), &[("APPDATA", &appdata)]),
            dropbox(&folder)
        );
    }

    #[test]
    fn a_folder_that_does_not_exist_is_not_created() {
        let tmp = TempDir::new();
        let root = tmp.path("OneDrive");
        let dir = root.join("Keel");
        assert_eq!(hazard(&dir, &[("OneDrive", &root)]), one_drive(&root));
        assert!(!root.exists());
    }

    #[test]
    fn a_file_in_place_of_a_folder_is_still_a_path_to_compare() {
        let tmp = TempDir::new();
        let root = tmp.path("OneDrive");
        fs::write(&root, b"x").unwrap();
        assert_eq!(
            hazard(&root.join("Keel"), &[("OneDrive", &root)]),
            one_drive(&root)
        );
    }

    #[test]
    fn known_folder_move() {
        let tmp = TempDir::new();
        let one_drive_root = tmp.path("OneDrive");
        // Known Folder Move redirects the roaming application data under OneDrive.
        let appdata = one_drive_root.join("AppData").join("Roaming");
        let vars = [
            ("APPDATA", appdata.as_path()),
            ("XDG_DATA_HOME", appdata.as_path()),
            ("OneDrive", one_drive_root.as_path()),
        ];
        let data_dir = default_data_dir_with(env(&vars)).unwrap();
        assert_eq!(data_dir, appdata.join("Keel"));
        assert_eq!(hazard(&data_dir, &vars), one_drive(&one_drive_root));

        let local = [
            ("APPDATA", tmp.path("Roaming")),
            ("XDG_DATA_HOME", tmp.path("Roaming")),
            ("OneDrive", one_drive_root.clone()),
        ];
        let local: Vec<(&str, &Path)> = local.iter().map(|(n, p)| (*n, p.as_path())).collect();
        let data_dir = default_data_dir_with(env(&local)).unwrap();
        assert_eq!(hazard(&data_dir, &local), None);
    }

    #[test]
    fn the_types_serialize_the_way_the_ui_will_read_them() {
        let found = SyncedFolder {
            provider: SyncProvider::OneDrive,
            root: PathBuf::from("root"),
        };
        assert_eq!(
            serde_json::to_value(&found).unwrap(),
            serde_json::json!({ "provider": "one_drive", "root": "root" })
        );
        assert_eq!(
            serde_json::to_value(SyncProvider::Dropbox).unwrap(),
            serde_json::json!("dropbox")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_is_not_unicode_does_not_panic() {
        use std::os::unix::ffi::OsStrExt;

        let tmp = TempDir::new();
        let root = tmp.path("OneDrive");
        let odd = root.join(std::ffi::OsStr::from_bytes(b"\xFFKeel"));
        assert_eq!(hazard(&odd, &[("OneDrive", &root)]), one_drive(&root));
        assert_eq!(
            hazard(
                &tmp.path("x").join(odd.file_name().unwrap()),
                &[("OneDrive", &root)]
            ),
            None
        );
    }
}
