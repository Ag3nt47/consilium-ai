use super::*;
use crate::restore::tests::{project, Folder};

fn data() -> Folder {
    let folder = Folder(std::env::temp_dir().join(format!("consilium-night-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir_all(&folder.0).unwrap();
    folder
}

fn text(at: &Path) -> Option<String> {
    std::fs::read_to_string(at).ok().map(|text| text.replace("\r\n", "\n"))
}

#[test]
fn a_job_works_apart_and_comes_back_as_a_branch() {
    let (data, project) = (data(), project());
    git(&project.0, &["remote", "add", "origin", "https://example.invalid/me/site.git"]).unwrap();
    git(&project.0, &["config", "user.name", "Someone"]).unwrap();
    std::fs::create_dir_all(project.0.join("node_modules/lib")).unwrap();
    std::fs::write(project.0.join("node_modules/lib/index.js"), "x").unwrap();
    let before = git(&project.0, &["rev-parse", "HEAD"]).unwrap();

    let (copy, base) = make(&data.0, &project.0, "1111-aaaa").unwrap();
    assert_eq!(base, before);
    assert!(git(&copy, &["remote"]).unwrap().is_empty(), "there is nowhere to push to");
    assert_eq!(git(&copy, &["config", "user.name"]).unwrap(), "Someone");
    assert!(copy.join("node_modules/lib/index.js").exists(), "the project's packages are there");
    assert_eq!(make(&data.0, &project.0, "1111-aaaa").unwrap().0, copy, "asking again finds the same copy");

    std::fs::write(copy.join("new.txt"), "made\n").unwrap();
    let commit = commit(&copy, "Night work").unwrap();
    assert_eq!(touched(&copy, &base).unwrap().len(), 1);
    // A reviewer's stray edits go away again.
    std::fs::write(copy.join("new.txt"), "edited\n").unwrap();
    std::fs::write(copy.join("stray.txt"), "x").unwrap();
    back_to(&copy, &commit).unwrap();
    assert_eq!((text(&copy.join("new.txt")).as_deref(), copy.join("stray.txt").exists()), (Some("made\n"), false));

    deliver(&project.0, &copy, "1111-aaaa", &commit).unwrap();
    assert!(!project.0.join("new.txt").exists(), "what the person has open is untouched");
    assert_eq!(git(&project.0, &["rev-parse", "HEAD"]).unwrap(), before);
    assert!(!merged(&project.0, "1111-aaaa"));
    git(&project.0, &["reset", "--quiet", "--hard"]).unwrap();
    merge(&project.0, "1111-aaaa", "Add a file", Some(&base)).unwrap();
    assert_eq!(text(&project.0.join("new.txt")).as_deref(), Some("made\n"));
    assert!(merged(&project.0, "1111-aaaa"));

    remove(&data.0, &project.0, "1111-aaaa", true).unwrap();
    assert!(!copy.exists());
    assert!(project.0.join("node_modules/lib/index.js").exists(), "only the link to the packages went");
    assert!(git(&project.0, &["branch", "--list", "consilium/*"]).unwrap().is_empty());
}

#[test]
fn a_merge_that_cannot_be_clean_changes_nothing() {
    let (data, project) = (data(), project());
    let (copy, base) = make(&data.0, &project.0, "2222").unwrap();
    std::fs::write(copy.join("old.txt"), "night\n").unwrap();
    let made = commit(&copy, "Night").unwrap();
    deliver(&project.0, &copy, "2222", &made).unwrap();

    std::fs::write(project.0.join("old.txt"), "day\n").unwrap();
    assert!(merge(&project.0, "2222", "x", None).unwrap_err().contains("not committed"));
    git(&project.0, &["commit", "--quiet", "-am", "Day"]).unwrap();
    assert!(merge(&project.0, "2222", "x", Some(&base)).unwrap_err().contains("moved on"));
    assert!(merge(&project.0, "2222", "x", None).unwrap_err().contains("nothing was changed"));
    assert_eq!(text(&project.0.join("old.txt")).as_deref(), Some("day\n"));
    assert!(git(&project.0, &["status", "--porcelain", "--untracked-files=no"]).unwrap().is_empty());
}

#[test]
fn only_one_git_project_can_have_a_night_shift() {
    let plain = data();
    assert!(repo_of(&plain.0).unwrap_err().contains("Git project"));
}

#[test]
fn git_is_never_given_a_path_only_windows_reads() {
    for (saved, read) in [(r"\\?\C:\work\shop", r"C:\work\shop"), (r"\\?\UNC\server\share\shop", r"\\server\share\shop"), (r"C:\work", r"C:\work"), ("/home/you/shop", "/home/you/shop")] {
        assert_eq!(plain(Path::new(saved)), PathBuf::from(read));
    }
}

/// A chosen project folder is saved in its full form, which on Windows begins with `\\?\`.
#[test]
fn a_project_saved_in_full_form_can_be_copied_and_delivered() {
    let (data, project) = (project(), project());
    let full = std::fs::canonicalize(&project.0).unwrap();
    let (copy, _) = make(&data.0, &full, "job-full-form").unwrap();
    let copy = std::fs::canonicalize(copy).unwrap();
    std::fs::write(copy.join("new.txt"), "x").unwrap();
    let commit = commit(&copy, "New").unwrap();
    deliver(&full, &copy, "job-full-form", &commit).unwrap();
    assert!(git(&full, &["show", &format!("{}:new.txt", branch("job-full-form"))]).is_ok());
}

#[test]
fn a_moved_branch_cannot_replace_the_reviewed_job() {
    let (data, project) = (data(), project());
    // The fixture starts dirty. Let the merge reach the reviewed-tip check.
    git(&project.0, &["commit", "--quiet", "-am", "Prepare the project"]).unwrap();
    let job = "3333";
    let (copy, base) = make(&data.0, &project.0, job).unwrap();
    std::fs::write(copy.join("new.txt"), "reviewed\n").unwrap();
    let reviewed = commit(&copy, "Ready").unwrap();
    deliver(&project.0, &copy, job, &reviewed).unwrap();
    let (patch, cut) = patch_at(&project.0, None, job, &base, Some(&reviewed)).unwrap();
    assert!(!cut && patch.contains("+reviewed"));
    assert!(!merged_commit(&project.0, "HEAD"));
    assert!(!merged_commit(&project.0, &base[..8]));
    assert!(!merged_commit(&project.0, &reviewed));

    std::fs::write(copy.join("new.txt"), "replacement\n").unwrap();
    let later = commit(&copy, "Other work").unwrap();
    deliver(&project.0, &copy, job, &later).unwrap();
    assert!(patch_at(&project.0, None, job, &base, Some(&reviewed)).is_err());
    assert!(merge_at(&project.0, job, "Ready", None, Some(&reviewed)).unwrap_err().contains("has changed"));
    assert_eq!(git(&project.0, &["rev-parse", "HEAD"]).unwrap(), base);
    assert!(!project.0.join("new.txt").exists());
    deliver(&project.0, &copy, job, &reviewed).unwrap();
    merge_at(&project.0, job, "Ready", None, Some(&reviewed)).unwrap();
    assert!(merged_commit(&project.0, &reviewed));
    assert!(!merged_commit(&project.0, &later));
    assert_eq!(text(&project.0.join("new.txt")).as_deref(), Some("reviewed\n"));
}

#[test]
fn a_proposal_review_never_falls_back_to_a_copy_or_reused_branch_name() {
    let (data, project) = (data(), project());
    for job in ["update:abcdef12", "evolve:abcdef12"] {
        let (copy, base) = make(&data.0, &project.0, job).unwrap();
        std::fs::write(copy.join("new.txt"), "proposal\n").unwrap();
        let reviewed = commit(&copy, "Proposed changes").unwrap();
        assert!(patch_at(&project.0, Some(&copy), job, &base, Some(&reviewed)).is_err());
        deliver(&project.0, &copy, job, &reviewed).unwrap();
        let (diff, cut) = patch_at(&project.0, None, job, &base, Some(&reviewed)).unwrap();
        assert!(!cut && diff.contains("+proposal"));
        // Even an identical patch from a different commit needs another review.
        git(&copy, &["commit", "--allow-empty", "-m", "New version"]).unwrap();
        let replacement = git(&copy, &["rev-parse", "HEAD"]).unwrap();
        deliver(&project.0, &copy, job, &replacement).unwrap();
        assert!(patch_at(&project.0, None, job, &base, Some(&reviewed)).is_err());
    }
}
