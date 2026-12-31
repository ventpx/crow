//! 提交与回滚的测试：在指定仓库提交完成之后收下结果。

use super::*;
use crate::app::git::form::FormKind;
use crate::app::input::context_menu::{MenuEntry, MenuTarget};
use crate::app::snapshot::{blank_app, paint, shoot_if_asked};
use crow_layout::Setting;

fn git_at(root: &Path, args: &[&str]) -> String {
    let mut command = std::process::Command::new("git");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let output = command.current_dir(root).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn repositories() -> (tempfile::TempDir, App) {
    workspace(&["active", "other"])
}

fn workspace(names: &[&str]) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let setup = |name: &str| {
        let root = dir.path().join(name);
        let remote = dir.path().join(format!("{name}.git"));
        git_at(dir.path(), &["init", "-b", "topic", name]);
        git_at(dir.path(), &["init", "--bare", remote.to_str().unwrap()]);
        git_at(&root, &["config", "user.name", "Crow Test"]);
        git_at(&root, &["config", "user.email", "test@example.com"]);
        git_at(&root, &["config", "commit.gpgSign", "false"]);
        git_at(&root, &["commit", "--allow-empty", "-m", "base"]);
        git_at(
            &root,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
    };
    for name in names {
        setup(name);
    }
    let mut app = blank_app(true);
    app.open_path(dir.path());
    app.config.repository_scan_depth = Some(1);
    app.settings_toggle(Setting::GitModule);
    assert_eq!(app.git.repositories.len(), names.len());
    assert_eq!(app.git.root, Some(app.git.repositories[0].clone()));
    (dir, app)
}

#[test]
fn publish_and_push_only_update_the_active_repository() {
    let (dir, mut app) = repositories();
    let root = dir.path().join("active");
    let remote = dir.path().join("active.git");
    let other_remote = dir.path().join("other.git");
    assert!(!app.switch_on(Setting::GitConfirmPush));
    assert_eq!(app.git_sync_state(), SyncState::Publish);
    app.git_sync();
    assert!(app.overlays.form_dialog.is_none() && app.overlays.alert.is_none());
    assert_eq!(
        git_at(&root, &["rev-parse", "@{u}"]),
        git_at(&root, &["rev-parse", "HEAD"])
    );
    assert!(git_at(&other_remote, &["branch", "--list"]).is_empty());

    git_at(&root, &["commit", "--allow-empty", "-m", "next"]);
    app.git_refresh();
    assert_eq!(app.git_sync_state(), SyncState::Push(1));
    app.run_branch_command(MenuCommand::GitPush);
    assert!(app.overlays.form_dialog.is_none() && app.overlays.alert.is_none());
    assert_eq!(
        git_at(&remote, &["rev-parse", "topic"]),
        git_at(&root, &["rev-parse", "HEAD"])
    );
    assert!(git_at(&other_remote, &["branch", "--list"]).is_empty());

    // 改写已推送的提交后，同步必须在强制推送之前停下。
    let before = git_at(&remote, &["rev-parse", "topic"]);
    git_at(
        &root,
        &["commit", "--amend", "--allow-empty", "-m", "rewritten"],
    );
    app.git_refresh();
    assert!(matches!(app.git_sync_state(), SyncState::Both { .. }));
    app.git_sync();
    assert!(app.overlays.alert.as_ref().unwrap().buttons[0].destructive);
    assert_eq!(git_at(&remote, &["rev-parse", "topic"]), before);
}

#[test]
fn rejected_push_offers_fetch_for_the_original_repository_without_merging() {
    let (dir, mut app) = repositories();
    let active = dir.path().join("active");
    let other = dir.path().join("other");
    let remote = dir.path().join("active.git");
    let local = git_at(&active, &["rev-parse", "HEAD"]);
    git_at(&other, &["commit", "--allow-empty", "-m", "remote change"]);
    git_at(
        &other,
        &["push", remote.to_str().unwrap(), "HEAD:refs/heads/topic"],
    );
    let published = git_at(&remote, &["rev-parse", "topic"]);

    app.git_sync();
    assert!(git_at(&active, &["branch", "-r", "--list", "origin/topic"]).is_empty());
    let action = app.notices.top().unwrap().action.clone().unwrap();
    assert_eq!(action, NoticeAction::GitFetch(active.clone()));
    assert!(action.secondary_label().is_some());
    app.git_switch_repository(1);
    app.perform_notice_action(action);
    assert_eq!(app.git.root.as_ref(), Some(&other));
    assert_eq!(git_at(&active, &["rev-parse", "origin/topic"]), published);
    assert_eq!(git_at(&active, &["rev-parse", "HEAD"]), local);
    assert_eq!(git_at(&remote, &["rev-parse", "topic"]), published);
    assert!(git_at(&other, &["branch", "-r", "--list", "origin/topic"]).is_empty());
}

#[test]
fn fetch_only_visits_other_repositories_when_requested() {
    let (dir, mut app) = repositories();
    let other = dir.path().join("other");
    git_at(&other, &["push", "origin", "topic"]);
    git_at(
        &dir.path().join("other.git"),
        &["branch", "marker", "topic"],
    );
    let marker = || git_at(&other, &["branch", "-r", "--list", "origin/marker"]);
    app.run_branch_command(MenuCommand::GitFetch);
    assert!(marker().is_empty());
    assert_eq!(app.git.repositories.len(), 2);
    app.run_commit_more_command(MenuCommand::GitFetchRepositories);
    assert!(marker().is_empty());
    app.state.commit_all_repositories = Some(true);
    toggle_repository(&mut app, CommitTarget::OtherRepository(1));
    assert_eq!(app.git.root.as_ref(), Some(&dir.path().join("active")));
    app.open_context_menu(MenuTarget::Repository(other.clone()), (20.0, 20.0));
    assert!(offers_push_selection(
        &app.overlays.context_menu.as_ref().unwrap().entries
    ));
    app.run_menu_command(MenuCommand::GitFetchRepositories);
    assert!(app.git.commit.selected_repositories.is_empty());
    assert_eq!(marker(), "origin/marker");
}

/// 模拟重新打开工作区，只有持久化的信任记录，尚未切换到第二个仓库。
fn saved_fetch_trust() -> (tempfile::TempDir, App, PathBuf) {
    let (dir, mut app) = repositories();
    let other = app.git.repositories[1].clone();
    git_at(&other, &["push", "origin", "topic"]);
    git_at(
        &dir.path().join("other.git"),
        &["branch", "marker", "topic"],
    );
    let hook = other.join(".git/hooks/pre-commit");
    crow_backend::testing::write_script(&hook, "#!/bin/sh\nexit 0\n");
    let git = app.git.tool.get().unwrap();
    let risks = git.inspect(&other).unwrap();
    assert!(risks.items.iter().any(|item| item == "hooks/pre-commit"));
    app.state.trust_repo(&other, risks.fingerprint);
    app.git.tool = Default::default();
    (dir, app, other)
}

#[test]
fn refresh_checks_the_active_path_even_when_two_hooks_are_identical() {
    let (dir, mut app, other) = saved_fetch_trust();
    let active = app.git.root.clone().unwrap();
    git_at(&active, &["push", "-u", "origin", "topic"]);
    git_at(
        &dir.path().join("active.git"),
        &["branch", "marker", "topic"],
    );
    crow_backend::testing::write_script(
        &active.join(".git/hooks/pre-commit"),
        "#!/bin/sh\nexit 0\n",
    );
    let marker = || git_at(&active, &["branch", "-r", "--list", "origin/marker"]);
    app.git_refresh();
    assert_eq!(app.git_sync_state(), SyncState::InSync);
    let git = app.git.tool.get().unwrap();
    let risks = git.known_untrusted(&active).unwrap();
    assert_eq!(Some(risks.fingerprint), app.state.trusted_repo(&other));
    assert!(app.overlays.alert.is_some());
    assert!(marker().is_empty());
    assert!(app.alert_key(&Key::Named(NamedKey::Tab), false));
    assert!(app.alert_key(&Key::Named(NamedKey::Enter), false));
    assert_eq!(app.state.trusted_repo(&active), Some(risks.fingerprint));
    app.git_sync();
    assert_eq!(marker(), "origin/marker");
    assert!(git_at(&other, &["branch", "-r", "--list", "origin/marker"]).is_empty());

    app.state.untrust_repo(&other);
    app.git_switch_repository(1);
    assert!(
        app.overlays
            .alert
            .as_ref()
            .unwrap()
            .message
            .contains("other")
    );
}

#[test]
fn manual_fetch_restores_saved_trust_for_selected_repositories() {
    let (_dir, mut app, other) = saved_fetch_trust();
    app.run_selected_repositories(
        app.git.repositories.clone(),
        MenuCommand::GitFetchRepositories,
    );
    assert_eq!(
        git_at(&other, &["branch", "-r", "--list", "origin/marker"]),
        "origin/marker"
    );
    assert!(app.overlays.alert.is_none());
    assert_ne!(app.git.root.as_ref(), Some(&other));

    git_at(&other, &["branch", "-dr", "origin/marker"]);
    app.apply_git_untrust(Some(&other));
    app.run_selected_repositories(
        app.git.repositories.clone(),
        MenuCommand::GitFetchRepositories,
    );
    assert!(git_at(&other, &["branch", "-r", "--list", "origin/marker"]).is_empty());
    assert_eq!(
        app.notices.top().unwrap().action,
        Some(NoticeAction::TrustGitRepository(other))
    );
}

#[test]
fn automatic_fetch_restores_saved_trust_for_inactive_repository() {
    let (_dir, mut app, other) = saved_fetch_trust();
    app.config.git_auto_fetch = Some(true);
    app.auto_fetch_tick(std::time::Instant::now());
    assert_eq!(
        git_at(&other, &["branch", "-r", "--list", "origin/marker"]),
        "origin/marker"
    );
    assert!(app.overlays.alert.is_none());
    assert_ne!(app.git.root.as_ref(), Some(&other));
}

#[test]
fn fetch_rechecks_hooks_before_using_cached_trust() {
    let (_dir, mut app, other) = saved_fetch_trust();
    app.git_refresh();
    let git = app.git.tool.get().unwrap();
    let saved = git.inspect(&other).unwrap().fingerprint;
    assert!(git.untrusted(&other).is_none());
    crow_backend::testing::write_script(
        &other.join(".git/hooks/pre-commit"),
        "#!/bin/sh\nexit 1\n",
    );
    let marker = || git_at(&other, &["branch", "-r", "--list", "origin/marker"]);
    app.config.git_auto_fetch = Some(true);
    app.auto_fetch_tick(std::time::Instant::now());
    assert!(marker().is_empty());
    assert!(app.overlays.alert.is_none());
    app.run_repo_sync_command(other.clone(), MenuCommand::GitFetch);
    assert!(marker().is_empty());
    let action = app.notices.top().unwrap().action.clone().unwrap();
    assert_eq!(action, NoticeAction::TrustGitRepository(other.clone()));
    app.perform_notice_action(action);
    assert!(
        app.overlays
            .alert
            .as_ref()
            .unwrap()
            .detail
            .contains("pre-commit")
    );
    assert!(app.alert_key(&Key::Named(NamedKey::Escape), false));
    assert_eq!(app.state.trusted_repo(&other), Some(saved));
    assert!(git.untrusted(&other).is_some());
    assert!(marker().is_empty());

    let changed = git.known_untrusted(&other).unwrap().fingerprint;
    app.answer_git_trust(&other, changed, true);
    app.run_repo_sync_command(other.clone(), MenuCommand::GitFetch);
    assert_eq!(marker(), "origin/marker");
    app.apply_git_untrust(None);
    git_at(&other, &["branch", "-dr", "origin/marker"]);
    app.auto_fetch_tick(std::time::Instant::now() + std::time::Duration::from_secs(360));
    assert!(marker().is_empty());
    assert!(app.overlays.alert.is_none());
}

fn toggle_repository(app: &mut App, target: CommitTarget) {
    app.pointer.modifiers = if cfg!(target_os = "macos") {
        winit::keyboard::ModifiersState::SUPER
    } else {
        winit::keyboard::ModifiersState::CONTROL
    };
    app.press_commit(target);
    app.pointer.modifiers = Default::default();
}

#[test]
fn selected_toolbar_pushes_only_shown_selection_without_a_second_prompt() {
    let (dir, mut app) = workspace(&["active", "backend", "frontend"]);
    app.state.commit_all_repositories = Some(true);
    app.git_read_summaries();
    app.set_sidebar(true);
    app.set_sidebar_view(crow_layout::SidebarView::Commit);
    let hit = |app: &App, target| app.hits.commit.iter().any(|(_, t)| *t == target);
    toggle_repository(&mut app, CommitTarget::OtherRepository(1));
    paint(&mut app);
    assert!(hit(&app, CommitTarget::ClearRepositories));
    app.press_commit(CommitTarget::ClearRepositories);
    paint(&mut app);
    assert!(hit(&app, CommitTarget::Sync));
    assert!(!hit(&app, CommitTarget::PushSelected));

    toggle_repository(&mut app, CommitTarget::OtherRepository(1));
    toggle_repository(&mut app, CommitTarget::OtherRepository(2));
    toggle_repository(&mut app, CommitTarget::CurrentRepository);
    paint(&mut app);
    assert!(hit(&app, CommitTarget::PushSelected));
    assert!(hit(&app, CommitTarget::FetchSelected));
    assert!(!hit(&app, CommitTarget::Sync));
    app.press_commit(CommitTarget::PushSelected);
    assert!(app.git.commit.selected_repositories.is_empty());
    assert!(app.overlays.form_dialog.is_none() && app.overlays.alert.is_none());
    assert!(git_at(&dir.path().join("active.git"), &["branch", "--list"]).is_empty());
    for name in ["backend", "frontend"] {
        let repo = dir.path().join(name);
        assert_eq!(
            git_at(&repo.with_extension("git"), &["rev-parse", "topic"]),
            git_at(&repo, &["rev-parse", "@{u}"])
        );
    }
}

#[test]
fn deselecting_active_keeps_the_single_remaining_push_target() {
    let (dir, mut app) = repositories();
    app.state.commit_all_repositories = Some(true);
    app.git_read_summaries();
    app.set_sidebar(true);
    app.set_sidebar_view(crow_layout::SidebarView::Commit);
    toggle_repository(&mut app, CommitTarget::OtherRepository(1));
    toggle_repository(&mut app, CommitTarget::CurrentRepository);
    paint(&mut app);
    assert!(
        app.hits
            .commit
            .iter()
            .any(|(_, hit)| *hit == CommitTarget::PushSelected)
    );
    assert_eq!(
        app.commit_repository_selection(),
        [dir.path().join("other")]
    );
    app.config.git_confirm_push = Some(true);
    app.press_commit(CommitTarget::PushSelected);
    let FormKind::Transfer(form) = &app.overlays.form_dialog.as_ref().unwrap().kind else {
        panic!("missing scoped push preview");
    };
    assert_eq!(form.repos.len(), 1);
    assert_eq!(form.repos[0].root, dir.path().join("other"));
    app.close_form_dialog();
    assert!(git_at(&dir.path().join("other.git"), &["branch", "--list"]).is_empty());
    app.config.git_confirm_push = Some(false);
    toggle_repository(&mut app, CommitTarget::OtherRepository(1));
    toggle_repository(&mut app, CommitTarget::CurrentRepository);
    paint(&mut app);
    app.press_commit(CommitTarget::PushSelected);
    assert!(git_at(&dir.path().join("active.git"), &["branch", "--list"]).is_empty());
    assert!(!git_at(&dir.path().join("other.git"), &["branch", "--list"]).is_empty());
}

#[test]
fn repository_menu_respects_deselection_and_never_falls_back_to_active() {
    let (dir, mut app) = workspace(&["active", "backend", "frontend"]);
    let backend = dir.path().join("backend");
    let frontend = dir.path().join("frontend");
    let active = dir.path().join("active");
    app.state.commit_all_repositories = Some(true);
    app.git_read_summaries();
    app.set_sidebar(true);
    app.set_sidebar_view(crow_layout::SidebarView::Commit);
    toggle_repository(&mut app, CommitTarget::OtherRepository(1));
    app.commit_list_key(&Key::Named(NamedKey::Escape));
    assert!(app.selected_commit_repositories(&backend).is_empty());
    toggle_repository(&mut app, CommitTarget::OtherRepository(1));
    toggle_repository(&mut app, CommitTarget::OtherRepository(2));
    toggle_repository(&mut app, CommitTarget::CurrentRepository);
    assert_eq!(app.git.root.as_ref(), Some(&active));
    assert!(app.selected_commit_repositories(&active).is_empty());
    assert_eq!(
        app.selected_commit_repositories(&backend),
        [backend.clone(), frontend.clone()]
    );
    shoot_if_asked(&mut app, "git-repositories-selected");
    app.open_context_menu(MenuTarget::Repository(backend.clone()), (130.0, 218.0));
    assert!(offers_push_selection(
        &app.overlays.context_menu.as_ref().unwrap().entries
    ));
    shoot_if_asked(&mut app, "git-repositories-menu");
    git_at(&frontend, &["remote", "remove", "origin"]);
    app.run_menu_command(MenuCommand::GitPushRepositories);
    assert!(app.overlays.form_dialog.is_none());
    assert!(git_at(&active.with_extension("git"), &["branch", "--list"]).is_empty());
    assert!(git_at(&backend.with_extension("git"), &["branch", "--list"]).is_empty());
}

fn offers_push_selection(entries: &[MenuEntry]) -> bool {
    entries.iter().any(|entry| match entry {
        MenuEntry::Item(MenuCommand::GitPushRepositories, _) => true,
        MenuEntry::Submenu(_, items) => offers_push_selection(items),
        _ => false,
    })
}

#[test]
fn ordinary_push_never_offers_other_repositories() {
    let (dir, mut app) = repositories();
    assert!(!offers_push_selection(&app.commit_more_menu()));
    app.push_to();
    let transfer = |app: &App| {
        let FormKind::Transfer(form) = &app.overlays.form_dialog.as_ref().unwrap().kind else {
            panic!("expected push preview");
        };
        form.repos.clone()
    };
    assert!(transfer(&app).is_empty());
    app.close_form_dialog();
    app.config.git_confirm_push = Some(true);
    app.git_sync();
    assert!(transfer(&app).is_empty());
    app.close_form_dialog();
    app.run_commit_more_command(MenuCommand::GitPushRepositories);
    assert!(app.overlays.form_dialog.is_none());
    assert!(git_at(&dir.path().join("other.git"), &["branch", "--list"]).is_empty());
}

#[test]
fn tree_push_targets_only_explicitly_selected_roots() {
    let (dir, mut app) = workspace(&["active", "backend", "frontend"]);
    let selected = [dir.path().join("backend"), dir.path().join("frontend")];
    let tree_menu = |app: &mut App, paths: &[PathBuf]| {
        app.editor.workspace.as_mut().unwrap().select_paths(paths);
        app.open_context_menu(MenuTarget::Tree(Some(paths[0].clone())), (20.0, 20.0));
        offers_push_selection(&app.overlays.context_menu.as_ref().unwrap().entries)
    };
    assert!(!tree_menu(&mut app, &selected[..1]));
    assert!(!tree_menu(
        &mut app,
        &[selected[0].clone(), dir.path().join("active.git")]
    ));
    app.config.git_confirm_push = Some(true);
    assert!(tree_menu(&mut app, &selected));
    app.run_menu_command(MenuCommand::GitPushRepositories);
    let FormKind::Transfer(form) = &app.overlays.form_dialog.as_ref().unwrap().kind else {
        panic!("expected push preview");
    };
    assert_eq!(form.repos.len(), 2);
    assert!(
        form.repos
            .iter()
            .all(|r| selected.contains(&r.root) && r.checked)
    );
    assert!(!app.dialog_layout().options.iter().any(|(part, _)| {
        matches!(
            part,
            crow_layout::DialogPart::Track | crow_layout::DialogPart::Copy
        )
    }));
    shoot_if_asked(&mut app, "git-push-selected");
    app.submit_form_dialog();
    assert!(git_at(&dir.path().join("active.git"), &["branch", "--list"]).is_empty());
    for repo in selected {
        assert_eq!(
            git_at(&repo.with_extension("git"), &["rev-parse", "topic"]),
            git_at(&repo, &["rev-parse", "@{u}"])
        );
    }
}

#[test]
fn outdated_preview_stops_before_pushing_any_repository() {
    let (dir, mut app) = repositories();
    app.config.git_confirm_push = Some(true);
    let selected = app.git.repositories.clone();
    app.run_selected_repositories(selected.clone(), MenuCommand::GitPushRepositories);
    assert!(app.overlays.form_dialog.is_some());
    git_at(&selected[1], &["switch", "-c", "changed"]);
    app.submit_form_dialog();
    let dialog = app.overlays.form_dialog.as_ref().unwrap();
    assert_eq!(
        dialog.error,
        Some(t!("git-push-preview-changed", name = "other"))
    );
    assert_ne!(app.notices.kind(), Some(NoticeKind::Error));
    for name in ["active.git", "other.git"] {
        assert!(git_at(&dir.path().join(name), &["branch", "--list"]).is_empty());
    }
}

#[test]
fn switching_repositories_keeps_drafts_and_picks_local() {
    let (dir, mut app) = repositories();
    let active = dir.path().join("active");
    let other = dir.path().join("other");
    for repo in &app.git.repositories {
        std::fs::write(repo.join("file.txt"), "base").unwrap();
        git_at(repo, &["add", "file.txt"]);
        git_at(repo, &["commit", "-m", "tracked"]);
        std::fs::write(repo.join("file.txt"), "changed").unwrap();
    }
    app.state.commit_all_repositories = Some(true);
    app.git.commit.set_staging(false);
    app.git_refresh();
    app.git_read_summaries();
    app.git.commit.message.set_text("active draft");
    app.press_commit(CommitTarget::OtherCheck(1, 0));
    assert_eq!(app.other_checked_count(), 1);
    app.git.commit.set_staging(true);
    app.git.commit.set_staging(false);
    assert_eq!(app.other_checked_count(), 0);
    assert_eq!(app.current_check_state(), Some(true));
    app.press_commit(CommitTarget::OtherRepository(1));
    assert_eq!(app.git.root.as_ref(), Some(&other));
    assert_eq!(app.git.commit.message.text(), "");
    assert_eq!(app.other_checked_count(), 0);
    assert_eq!(app.current_check_state(), Some(true));
    app.git.commit.message.set_text("other draft");
    app.confirm_commit_and_push();
    assert_eq!(git_at(&other, &["log", "-1", "--format=%s"]), "other draft");
    assert_eq!(git_at(&active, &["log", "-1", "--format=%s"]), "tracked");
    assert!(git_at(&dir.path().join("active.git"), &["branch", "--list"]).is_empty());
    app.git_switch_repository(0);
    assert_eq!(app.git.commit.message.text(), "active draft");
    assert_eq!(app.current_check_state(), Some(true));
}

#[test]
fn only_fixup_and_squash_add_a_row_to_the_commit_card() {
    let (dir, mut app) = workspace(&["active"]);
    let root = dir.path().join("active");
    std::fs::write(root.join("file.txt"), "change").unwrap();
    git_at(&root, &["add", "file.txt"]);
    app.git_refresh();
    app.set_sidebar(true);
    app.set_sidebar_view(crow_layout::SidebarView::Commit);
    app.panels.sidebar.width = 210.0;
    app.git.commit.message.set_text("current only");
    shoot_if_asked(&mut app, "git-commit-card");
    let parts = app.commit_parts();
    assert_eq!(parts.message.y, parts.card.unwrap().y);
    assert!(app.commit_pushes());

    app.press_commit(CommitTarget::More);
    app.run_menu_command(MenuCommand::CommitAmend);
    assert_eq!(app.menu_check(MenuCommand::CommitAmend), Some(true));
    assert_eq!(app.git.commit.message.text(), "base");
    assert!(!app.commit_pushes());
    shoot_if_asked(&mut app, "git-commit-amending");
    let parts = app.commit_parts();
    assert_eq!(parts.message.y, parts.card.unwrap().y);

    app.press_commit(CommitTarget::More);
    app.run_menu_command(MenuCommand::CommitAmend);
    assert_eq!(app.git.commit.message.text(), "current only");
    assert!(app.commit_pushes());
    for squash in [false, true] {
        app.start_commit_into(git_at(&root, &["rev-parse", "HEAD"]), squash);
        paint(&mut app);
        let row = app.commit_parts().into.unwrap();
        crate::app::snapshot::click(&mut app, (row.x + 7.0, row.y + row.h / 2.0));
        assert!(app.git.commit.into.is_none());
        assert_eq!(app.git.commit.message.text(), "current only");
    }
    assert_eq!(git_at(&root, &["log", "-1", "--format=%s"]), "base");
}

#[test]
fn commit_shortcuts_keep_local_commit_and_push_distinct() {
    let (dir, mut app) = repositories();
    let repo = dir.path().join("active");
    let remote = dir.path().join("active.git");
    app.git.commit.set_staging(true);
    for message in ["local", "published"] {
        std::fs::write(repo.join("file.txt"), message).unwrap();
        git_at(&repo, &["add", "file.txt"]);
        app.git_refresh();
        app.git.commit.message.set_text(message);
        app.git.commit.committed = None;
        assert!(app.commit_pushes());
        if message == "published" {
            app.pointer.modifiers = winit::keyboard::ModifiersState::ALT;
        }
        assert!(app.commit_message_key(&Key::Named(NamedKey::Enter), true, false));
        assert_eq!(git_at(&repo, &["log", "-1", "--format=%s"]), message);
        if message == "local" {
            assert!(git_at(&remote, &["branch", "--list"]).is_empty());
        }
    }
    assert_eq!(
        git_at(&remote, &["log", "-1", "--format=%s", "topic"]),
        "published"
    );
}

#[test]
fn committing_only_another_index_never_publishes_the_active_branch() {
    let (dir, mut app) = repositories();
    let other = dir.path().join("other");
    std::fs::write(other.join("file.txt"), "content").unwrap();
    git_at(&other, &["add", "file.txt"]);
    app.state.commit_all_repositories = Some(true);
    app.git.commit.set_staging(true);
    app.git_refresh();
    app.git_read_summaries();
    app.press_commit(CommitTarget::OtherGroupFiles(1, OtherGroup::Staged));
    app.git.commit.message.set_text("other only");
    let targets = app.cross_commit_targets().unwrap();
    assert!(targets.contains("other") && !targets.contains("active"));
    app.git_commit_and_push();
    assert_eq!(
        git_at(
            &dir.path().join("other.git"),
            &["log", "-1", "--format=%s", "topic"]
        ),
        "other only"
    );
    assert!(git_at(&dir.path().join("active.git"), &["branch", "--list"]).is_empty());
}

#[test]
fn showing_other_indexes_does_not_commit_or_push_them() {
    let (dir, mut app) = repositories();
    let other = dir.path().join("other");
    let before = git_at(&other, &["rev-parse", "HEAD"]);
    for repo in &app.git.repositories {
        std::fs::write(repo.join("file.txt"), "content").unwrap();
        git_at(repo, &["add", "file.txt"]);
    }
    app.state.commit_all_repositories = Some(true);
    app.git.commit.set_staging(true);
    app.git_refresh();
    app.git_read_summaries();
    app.set_sidebar(true);
    app.set_sidebar_view(crow_layout::SidebarView::Commit);
    app.git.commit.message.set_text("current only");
    shoot_if_asked(&mut app, "git-index-scope");
    let select = CommitTarget::OtherGroupFiles(1, OtherGroup::Staged);
    assert!(app.hits.commit.iter().any(|(_, hit)| *hit == select));
    assert_eq!(app.commit_scope(), Some(CommitScope::Staged(1)));
    app.press_commit(select);
    assert_eq!(app.commit_scope(), Some(CommitScope::Staged(2)));
    assert_eq!(app.other_commit_names(), ["other"]);
    app.press_commit(select);
    assert!(app.other_reformat_paths().is_empty());
    assert!(app.commit_pushes());
    app.press_commit(CommitTarget::Commit);
    assert!(app.overlays.alert.is_none() && app.overlays.form_dialog.is_none());
    let remote = dir.path().join("active.git");
    assert_eq!(
        git_at(&remote, &["log", "-1", "--format=%s", "topic"]),
        "current only"
    );
    assert_eq!(git_at(&other, &["rev-parse", "HEAD"]), before);
    assert_eq!(
        git_at(&other, &["diff", "--cached", "--name-only"]),
        "file.txt"
    );
    assert!(git_at(&dir.path().join("other.git"), &["branch", "--list"]).is_empty());
}

impl App {
    /// 测试用：在 `root` 里提交好了，收下结果。
    pub(in crate::app) fn committed_in(&mut self, root: &Path) {
        let outcome = Outcome::Committed {
            result: Ok("abc1234".into()),
            message: "msg".into(),
            root: root.into(),
            pushes: false,
            own: true,
        };
        let _ = self.git.commit.results.0.send(outcome);
        self.poll_commit();
    }
}
