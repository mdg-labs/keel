//! `lies_in_workspace`: which destinations a client writes no file to, and that a backup refuses
//! the same ones. Every test works in temporary directories it creates and removes.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use keel_core::{BackupOptions, KeelError, ValidationError, lies_in_workspace};

use crate::common::{TempDir, create};

const FORCE: BackupOptions = BackupOptions {
    replace: true,
    document_only: false,
};

/// Makes `at` a link to the folder `to`: a junction on Windows, which needs no privilege.
fn link_folder(at: &Path, to: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
    #[cfg(windows)]
    {
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(at)
            .arg(to)
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
}

fn unlink_folder(at: &Path) {
    fs::remove_dir(at).or_else(|_| fs::remove_file(at)).unwrap();
}

/// `path`, which exists, as the administrative share of its drive names it: a second path to it
/// that no canonical local path is the start of. `None` where this machine does not serve that
/// share to this user, and everywhere but on Windows.
fn through_a_share(path: &Path) -> Option<PathBuf> {
    let real = fs::canonicalize(path).unwrap();
    let (drive, rest) = real.to_str()?.strip_prefix(r"\\?\")?.split_once(r":\")?;
    let shared = PathBuf::from(format!(r"\\localhost\{drive}$\{rest}"));
    fs::metadata(&shared).is_ok().then_some(shared)
}

#[test]
fn a_second_path_to_the_workspace_folder_is_the_workspace_folder() {
    let tmp = TempDir::new();
    let dir = tmp.path("ws");
    let mut core = create(&dir);
    let beside = tmp.path("ws-beside");
    fs::create_dir_all(&beside).unwrap();
    let Some(shared) = through_a_share(&dir) else {
        eprintln!("skipped: no administrative share of this drive can be read here");
        return;
    };
    let manifest = fs::read(dir.join("workspace.json")).unwrap();

    for dest in [
        shared.join("workspace.json"),
        shared.join("doc").join("new.json"),
        shared.join("not there").join("new.json"),
    ] {
        assert!(lies_in_workspace(&dir, &dest).unwrap(), "{dest:?}");
    }
    // The workspace folder itself named through the share is the same folder too.
    assert!(lies_in_workspace(&shared, &dir.join("new.json")).unwrap());
    let outside = through_a_share(&beside).unwrap().join("new.json");
    assert!(!lies_in_workspace(&dir, &outside).unwrap(), "{outside:?}");

    let refused = core.backup(&shared.join("workspace.json"), FORCE);
    assert!(
        matches!(
            refused,
            Err(KeelError::Validation(ValidationError::BackupDestination(_)))
        ),
        "{refused:?}"
    );
    assert_eq!(fs::read(dir.join("workspace.json")).unwrap(), manifest);
}

#[test]
fn a_destination_lies_in_the_workspace_folder_only_when_writing_it_would_write_there() {
    let tmp = TempDir::new();
    let dir = tmp.path("ws");
    let core = create(&dir);
    let elsewhere = tmp.path("elsewhere");
    let beside = tmp.path("ws-beside");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::create_dir_all(&beside).unwrap();
    assert_eq!(core.folder(), dir);
    let into = elsewhere.join("into");
    link_folder(&into, &dir.join("doc"));
    let out_of = dir.join("out-of");
    link_folder(&out_of, &elsewhere);

    let inside = [
        dir.join("workspace.json"),
        dir.join("new.json"),
        dir.join("doc").join("..").join("new.json"),
        dir.join("not there").join("new.json"),
        dir.join("not there").join("nor this").join("new.json"),
        dir.join("workspace.json").join("below a file"),
        into.join("new.json"),
        into.join("not there").join("new.json"),
        into.clone(),
        // The link itself is a file of the workspace folder, whatever it leads to.
        out_of.clone(),
    ];
    let outside = [
        dir.clone(),
        elsewhere.join("new.json"),
        beside.join("new.json"),
        dir.join("..").join("elsewhere").join("new.json"),
        elsewhere.join("not there").join("new.json"),
        out_of.join("new.json"),
    ];
    for dest in &inside {
        assert!(lies_in_workspace(&dir, dest).unwrap(), "{dest:?}");
    }
    for dest in &outside {
        assert!(!lies_in_workspace(&dir, dest).unwrap(), "{dest:?}");
    }
    if cfg!(windows) {
        let shouted = Path::new(&dir.to_str().unwrap().to_uppercase()).join("new.json");
        assert!(lies_in_workspace(&dir, &shouted).unwrap(), "{shouted:?}");
    }

    unlink_folder(&into);
    unlink_folder(&out_of);
}

#[test]
fn a_workspace_folder_that_cannot_be_looked_at_is_an_error_and_not_outside() {
    let tmp = TempDir::new();

    let told = lies_in_workspace(&tmp.path("not there"), &tmp.path("new.json"));

    assert!(told.is_err(), "{told:?}");
}

#[test]
fn a_backup_refuses_by_the_same_rule_and_in_the_same_words() {
    let tmp = TempDir::new();
    let dir = tmp.path("ws");
    let mut core = create(&dir);
    let dest = dir.join("not there").join("home.keelbackup");

    let refused = core.backup(&dest, FORCE);
    let Err(KeelError::Validation(ValidationError::BackupDestination(why))) = refused else {
        panic!("not a refused destination: {refused:?}");
    };

    let other = KeelError::from(ValidationError::InsideWorkspace {
        destination: dest.display().to_string(),
        written: "an export",
    });
    assert_eq!(
        other.to_string(),
        format!("invalid: {why}").replace("a backup is", "an export is")
    );
    // A folder that is not there outside the workspace is still a failure to write.
    let outside = tmp.path("not there").join("home.keelbackup");
    let failed = core.backup(&outside, FORCE);
    assert!(matches!(failed, Err(KeelError::Storage(_))), "{failed:?}");
}
