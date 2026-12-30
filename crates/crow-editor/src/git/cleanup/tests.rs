use super::*;
use crate::git::tests::{fixtures, real_git};

fn with_repo(check: impl FnOnce(&Git, &Path)) {
    let Some(git) = real_git() else { return };
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let base = crate::test_util::scratch(&format!("cleanup-{id}"));
    let root = base.join("repo");
    std::fs::create_dir(&root).unwrap();
    fixtures::init_repo(&root);
    let run = |args: &[&str]| git.operate(&root, args).unwrap();
    run(&["init", "--bare", "-b", "main", "../remote.git"]);
    run(&["remote", "add", "origin", "../remote.git"]);
    std::fs::write(root.join("tracked"), "base\n").unwrap();
    run(&["add", "tracked"]);
    run(&["commit", "-m", "initial"]);
    run(&["push", "-u", "origin", "main"]);
    run(&["switch", "-c", "refeact/pad"]);
    run(&["commit", "--allow-empty", "-m", "pad"]);
    run(&["push", "-u", "origin", "refeact/pad"]);
    run(&["branch", "pad-only"]);
    run(&["switch", "main"]);
    run(&["branch", "common"]);
    run(&["branch", "local-only"]);
    run(&["branch", "keep"]);
    run(&["branch", "live"]);
    run(&["push", "-u", "origin", "common", "pad-only", "keep", "live"]);
    run(&["push", "origin", "--delete", "common", "pad-only", "keep"]);
    check(&git, &root);
    fixtures::remove_repo(&base).unwrap();
}

fn names(plan: &CleanupPlan) -> Vec<&str> {
    plan.candidates.iter().map(|b| b.name.as_str()).collect()
}

#[test]
fn any_all_default_and_explicit_selection() {
    with_repo(|git, root| {
        let favorites = CleanupProtection {
            favorites: vec![(false, "keep".to_owned())],
            ..Default::default()
        };
        let scan = |rule: &BranchCleanup| git.preview_cleanup(root, rule, &favorites).unwrap();
        let mut rule = BranchCleanup::default();
        assert_eq!(names(&scan(&rule)), ["common"]);
        rule.targets = vec!["origin/main".into(), "origin/refeact/pad".into()];
        rule.require_all = true;
        assert_eq!(names(&scan(&rule)), ["common"]);
        git.operate(root, &["push", "origin", "main:release/2027"])
            .unwrap();
        rule.targets.push("origin/release/2027".into());
        assert_eq!(names(&scan(&rule)), ["common"]);
        rule.require_all = false;
        let mut plan = scan(&rule);
        assert_eq!(names(&plan), ["common", "pad-only"]);
        plan.candidates.remove(0);
        assert_eq!(git.execute_cleanup(root, &rule, &favorites, &plan), Ok(1));
        git.operate(root, &["branch", "pad-only"]).unwrap();
        assert!(
            git.cleanup_read(root, &["config", "--get", "branch.pad-only.merge"])
                .is_err()
        );
        assert_eq!(names(&scan(&rule)), ["common"]);
        assert_eq!(
            git.cleanup_after_fetch(root, &rule, &favorites),
            Ok(CleanupResult::Disabled)
        );
        rule.automatic = true;
        assert_eq!(
            git.cleanup_after_fetch(root, &rule, &favorites),
            Ok(CleanupResult::Removed(1))
        );
        assert_eq!(
            git.cleanup_after_fetch(root, &rule, &favorites),
            Ok(CleanupResult::NoMatch)
        );
        let branches = git.branches(root, &Cancel::default()).unwrap();
        for name in [
            "main",
            "refeact/pad",
            "live",
            "keep",
            "local-only",
            "origin/main",
            "origin/refeact/pad",
        ] {
            assert!(branches.iter().any(|b| b.name == name), "{name}");
        }
    });
}

#[test]
fn stale_preview_or_new_local_commit_never_deletes() {
    with_repo(|git, root| {
        let rule = BranchCleanup::default();
        let plan = git
            .preview_cleanup(root, &rule, &CleanupProtection::default())
            .unwrap();
        git.operate(root, &["switch", "common"]).unwrap();
        git.operate(root, &["commit", "--allow-empty", "-m", "private"])
            .unwrap();
        git.operate(root, &["switch", "main"]).unwrap();
        assert!(
            git.execute_cleanup(root, &rule, &CleanupProtection::default(), &plan)
                .is_err()
        );
        assert!(
            git.apply_cleanup(root, &plan, &CleanupProtection::default())
                .is_err()
        );
        assert_eq!(
            names(
                &git.preview_cleanup(root, &rule, &CleanupProtection::default())
                    .unwrap()
            ),
            ["keep"]
        );
        git.operate(root, &["worktree", "add", "../held", "keep"])
            .unwrap();
        git.operate(root, &["worktree", "lock", "../held"]).unwrap();
        assert!(
            git.preview_cleanup(root, &rule, &CleanupProtection::default())
                .unwrap()
                .candidates
                .is_empty()
        );
    });
}

#[test]
fn recreated_upstream_missing_target_and_network_failure_stop_cleanup() {
    with_repo(|git, root| {
        let mut rule = BranchCleanup::default();
        let plan = git
            .preview_cleanup(root, &rule, &CleanupProtection::default())
            .unwrap();
        git.operate(root, &["push", "origin", "common"]).unwrap();
        assert!(
            git.execute_cleanup(root, &rule, &CleanupProtection::default(), &plan)
                .is_err()
        );
        rule.targets = vec!["origin/main".into(), "origin/missing".into()];
        assert!(
            git.preview_cleanup(root, &rule, &CleanupProtection::default())
                .is_err()
        );
        git.operate(root, &["remote", "set-url", "origin", "../missing.git"])
            .unwrap();
        assert!(
            git.preview_cleanup(
                root,
                &BranchCleanup::default(),
                &CleanupProtection::default()
            )
            .is_err()
        );
        assert!(
            git.branches(root, &Cancel::default())
                .unwrap()
                .iter()
                .any(|b| b.name == "keep")
        );
    });
}

#[test]
fn completed_worktree_requires_clean_closed_directory_and_separate_opt_in() {
    with_repo(|git, root| {
        let mut rule = BranchCleanup {
            automatic: true,
            ..Default::default()
        };
        let mut protection = CleanupProtection {
            favorites: vec![(false, "keep".into())],
            ..Default::default()
        };
        git.operate(root, &["worktree", "add", "../held", "common"])
            .unwrap();
        let held = root.parent().unwrap().join("held");
        let scan = |p: &CleanupProtection| git.preview_cleanup(root, &rule, p).unwrap();
        let plan = scan(&protection);
        assert_eq!(names(&plan), ["common", "common"]);
        assert_eq!(plan.candidates[0].worktree.as_ref(), Some(&held));
        assert_eq!(
            git.cleanup_after_fetch(root, &rule, &protection),
            Ok(CleanupResult::NoMatch)
        );
        protection.open.push(held.clone());
        assert!(scan(&protection).candidates.is_empty());
        protection.open.clear();
        std::fs::write(held.join("private"), "keep me").unwrap();
        assert!(
            git.execute_cleanup(root, &rule, &protection, &plan)
                .is_err()
        );
        std::fs::write(root.join(".git/info/exclude"), "private\n").unwrap();
        assert!(scan(&protection).candidates.is_empty());
        std::fs::remove_file(held.join("private")).unwrap();
        rule.automatic = false;
        rule.automatic_worktrees = true;
        assert_eq!(
            git.cleanup_after_fetch(root, &rule, &protection),
            Ok(CleanupResult::Removed(1))
        );
        assert!(!held.exists());
        assert_eq!(
            names(&git.preview_cleanup(root, &rule, &protection).unwrap()),
            ["common"]
        );
    });
}

#[test]
fn manual_cleanup_removes_worktree_before_checked_branch() {
    with_repo(|git, root| {
        let rule = BranchCleanup::default();
        let protection = CleanupProtection::default();
        git.operate(root, &["worktree", "add", "../held", "common"])
            .unwrap();
        let mut plan = git.preview_cleanup(root, &rule, &protection).unwrap();
        plan.candidates.retain(|c| c.name == "common");
        assert_eq!(git.execute_cleanup(root, &rule, &protection, &plan), Ok(2));
        assert_eq!(
            names(&git.preview_cleanup(root, &rule, &protection).unwrap()),
            ["keep"]
        );
    });
}

#[test]
fn automatic_cleanup_respects_cancellation_dirty_index_and_hidden_changes() {
    with_repo(|git, root| {
        let rule = BranchCleanup {
            automatic: true,
            automatic_worktrees: true,
            ..Default::default()
        };
        let protection = CleanupProtection {
            favorites: vec![(false, "keep".into())],
            ..Default::default()
        };
        git.operate(root, &["worktree", "add", "../held", "common"])
            .unwrap();
        let held = root.parent().unwrap().join("held");
        let cleanup = || git.cleanup_after_fetch(root, &rule, &protection);
        protection.cancelled.store(true, Ordering::Release);
        assert_eq!(cleanup(), Ok(CleanupResult::Cancelled));
        protection.cancelled.store(false, Ordering::Release);
        std::fs::write(held.join("tracked"), "uncommitted\n").unwrap();
        assert_eq!(cleanup(), Ok(CleanupResult::NoMatch));
        git.operate(&held, &["update-index", "--assume-unchanged", "tracked"])
            .unwrap();
        assert_eq!(cleanup(), Ok(CleanupResult::NoMatch));
        git.operate(&held, &["update-index", "--no-assume-unchanged", "tracked"])
            .unwrap();
        git.operate(&held, &["add", "tracked"]).unwrap();
        assert_eq!(cleanup(), Ok(CleanupResult::NoMatch));
        assert_eq!(
            std::fs::read_to_string(held.join("tracked")).unwrap(),
            "uncommitted\n"
        );
        std::fs::write(held.join("tracked"), "base\n").unwrap();
        git.operate(&held, &["add", "tracked"]).unwrap();
        assert_eq!(cleanup(), Ok(CleanupResult::Removed(2)));
        assert!(!held.exists());
    });
}
