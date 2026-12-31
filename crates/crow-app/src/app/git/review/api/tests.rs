use super::*;
use crate::app::NoticeAction;
use crate::app::snapshot::blank_app;
use crow_editor::git::{PushedBranch, WebRepo};
use std::cell::RefCell;
use std::collections::VecDeque;

type Fixture = (&'static str, Option<Json>, &'static str);
thread_local! {static CALLS:RefCell<Option<VecDeque<Fixture>>>=const{RefCell::new(None)};}
pub(super) fn response(path: &str, body: Option<&Json>) -> Option<Option<Json>> {
    CALLS.with(|q| {
        let mut q = q.borrow_mut();
        let (expected, payload, result) = q.as_mut()?.pop_front().expect("unexpected API call");
        assert_eq!(path, expected);
        assert_eq!(body, payload.as_ref());
        Some(Json::parse(result))
    })
}
fn mock(calls: Vec<Fixture>) {
    CALLS.with(|q| *q.borrow_mut() = Some(calls.into()));
}
fn done() {
    CALLS.with(|q| assert!(q.take().unwrap().is_empty()));
}
fn fixture(github: bool) -> Review {
    let host = if github { "github.com" } else { "gitlab.com" };
    let repo = WebRepo::of(&format!("git@{host}:me/app.git"), |_| None).unwrap();
    Review {
        push: PushedBranch {
            root: "repo".into(),
            repo,
            branch: "fix/a+b".into(),
            iid: None,
        },
        host: host.into(),
        project: "me/app".into(),
        target: "team/app".into(),
        branch: "dev".into(),
        api: true,
        step: Step::Target,
        preview: String::new(),
        revision: String::new(),
        title: String::new(),
        description: String::new(),
        draft: false,
        reviewers: String::new(),
        labels: String::new(),
        squash: false,
        remove: false,
    }
}
const PULLS: &str = "repos/team/app/pulls?state=open&head=me%3Afix%2Fa%2Bb&base=dev";
const COMPARE: &str = "repos/team/app/compare/dev...me%3Afix%2Fa%2Bb";
const DIFF: &str = r#"{"ahead_by":1,"commits":[{"sha":"ab","commit":{"message":"title"}}],"files":[{"filename":"a.rs"}]}"#;

#[test]
fn preview_then_confirm_fork_pr_once() {
    let mut app = blank_app(true);
    let r = fixture(true);
    mock(vec![(PULLS, None, "[]"), (COMPARE, None, DIFF)]);
    app.show_review(r);
    app.submit_form_dialog();
    done();
    let d = app.overlays.form_dialog.as_mut().unwrap();
    assert_eq!(d.name.text(), "title");
    d.checkout = true;
    d.second.set_text("body");
    app.submit_form_dialog();
    let d = app.overlays.form_dialog.as_mut().unwrap();
    d.name.set_text("alice");
    d.second.set_text("ui");
    mock(vec![
        (PULLS, None, "[]"),
        (COMPARE, None, DIFF),
        (
            "repos/team/app/pulls",
            Json::parse(
                r#"{"head":"me:fix/a+b","head_repo":"app","base":"dev","title":"title","body":"body","draft":true}"#,
            ),
            r#"{"number":7}"#,
        ),
        (
            "repos/team/app/pulls/7/requested_reviewers",
            Json::parse(r#"{"reviewers":["alice"]}"#),
            "{}",
        ),
        (
            "repos/team/app/issues/7/labels",
            Json::parse(r#"{"labels":["ui"]}"#),
            "[]",
        ),
        (
            "repos/team/app/pulls/7",
            None,
            r#"{"mergeable_state":"clean","head":{"sha":"ab"}}"#,
        ),
        (
            "repos/team/app/commits/ab/check-runs",
            None,
            r#"{"check_runs":[{"conclusion":"success"}]}"#,
        ),
    ]);
    app.submit_form_dialog();
    done();
    assert!(app.overlays.form_dialog.is_none());
    let saved = crow_config::State::parse(&app.state.to_json());
    assert_eq!(
        saved.review_targets["https://github.com/me/app"],
        "team/app:dev"
    );
}

#[test]
fn gitlab_fork_reviewers_and_merge_options() {
    let mut app = blank_app(true);
    let r = fixture(false);
    let check = vec![
        ("projects/me%2Fapp", None, r#"{"id":1}"#),
        (
            "projects/team%2Fapp/merge_requests?state=opened&scope=all&source_branch=fix%2Fa%2Bb&target_branch=dev",
            None,
            "[]",
        ),
        ("projects/team%2Fapp", None, r#"{"id":2}"#),
        (
            "projects/me%2Fapp/repository/compare?from=dev&to=fix%2Fa%2Bb&from_project_id=2",
            None,
            r#"{"commit":{"id":"aa"},"commits":[{"title":"fix"}],"diffs":[{"new_path":"a"}]}"#,
        ),
    ];
    mock(check.clone());
    app.show_review(r);
    app.submit_form_dialog();
    done();
    app.overlays.form_dialog.as_mut().unwrap().checkout = true;
    app.submit_form_dialog();
    assert_eq!(app.dialog_layout().options.len(), 2);
    let d = app.overlays.form_dialog.as_mut().unwrap();
    d.name.set_text("alice");
    d.second.set_text("ui");
    d.checkout = true;
    d.copy = true;
    let mut calls = check;
    calls.extend([("users?username=alice",None,r#"[{"username":"alice","id":11}]"#),
        ("projects/team%2Fapp",None,r#"{"id":2}"#),
        ("projects/me%2Fapp/merge_requests",Json::parse(r#"{"title":"Draft: fix","source_branch":"fix/a+b","target_branch":"dev","description":"","target_project_id":2,"squash":true,"remove_source_branch":true,"reviewer_ids":[11],"labels":"ui"}"#),r#"{"iid":8}"#),
        ("projects/team%2Fapp/merge_requests/8",None,r#"{"detailed_merge_status":"checking","head_pipeline":{"status":"running"}}"#)]);
    mock(calls);
    app.submit_form_dialog();
    done();
    assert!(app.overlays.form_dialog.is_none());
}

#[test]
fn existing_request_filters_other_forks() {
    mock(vec![
        (
            PULLS,
            None,
            r#"[{"number":3,"head":{"repo":{"full_name":"else/app"}}},{"number":4,"head":{"repo":{"full_name":"me/app"}}}]"#,
        ),
        (
            "repos/team/app/pulls/4",
            None,
            r#"{"mergeable_state":"clean"}"#,
        ),
    ]);
    let Reply::Link(_, _, url, status, false) = fixture(true).execute(1).unwrap() else {
        panic!()
    };
    assert_eq!(url, "https://github.com/team/app/pull/4");
    assert!(status.contains("clean"));
    done();
}

#[test]
fn empty_changed_and_unavailable_never_post() {
    for diff in ["", r#"{"ahead_by":0,"commits":[],"files":[]}"#, DIFF] {
        let mut r = fixture(true);
        r.step = Step::Options;
        mock(vec![(PULLS, None, "[]"), (COMPARE, None, diff)]);
        assert!(r.execute(1).is_err());
        done();
    }
    mock(vec![(PULLS, None, "")]);
    assert!(fixture(true).execute(2).is_err());
    done();
}
#[test]
fn target_validation_cancel_and_web_fallback() {
    let mut app = blank_app(true);
    let mut r = fixture(true);
    assert!(!r.valid_target("me/app", "fix/a+b"));
    assert!(r.valid_target("team/app", "fix/a+b"));
    assert!(!r.valid_target("../app", "dev"));
    assert!(!r.valid_target("https://other/app", "dev"));
    assert_eq!(
        r.browser(),
        "https://github.com/team/app/compare/dev...me:fix%2Fa%2Bb?expand=1"
    );
    r.api = false;
    app.show_review(r);
    app.close_form_dialog();
    assert!(app.state.review_targets.is_empty());
    assert!(
        fixture(false)
            .browser()
            .contains("source_branch%5D=fix%2Fa%2Bb")
    );
}

#[test]
fn gitlab_web_push_offers_a_direct_link_to_the_same_project() {
    let mut app = blank_app(true);
    let mut push = fixture(false).push;
    push.repo = WebRepo::of("git@gitlab.example.com:team/app.git", |_| None).unwrap();
    push.branch = "fix/放假".into();
    app.state
        .review_targets
        .insert(push.repo.base.clone(), "team/app:main".into());
    app.offer_merge_request(push, false);

    assert!(app.overlays.form_dialog.is_none());
    assert_eq!(
        app.notices.top().unwrap().action,
        Some(NoticeAction::MergeRequest {
            url: concat!(
                "https://gitlab.example.com/team/app/-/merge_requests/new",
                "?merge_request%5Bsource_branch%5D=fix%2F%E6%94%BE%E5%81%87",
                "&merge_request%5Btarget_branch%5D=main",
            )
            .into(),
            existing: false,
        })
    );
}

#[test]
fn only_same_project_gitlab_web_reviews_skip_target_selection() {
    let mut r = fixture(false);
    r.api = false;
    assert!(matches!(r.clone().into_action(), NoticeAction::Review(_)));
    r.target = r.project.clone();
    r.api = true;
    assert!(matches!(r.clone().into_action(), NoticeAction::Review(_)));
    r.api = false;
    r.branch = r.push.branch.clone();
    assert!(matches!(r.clone().into_action(), NoticeAction::Review(_)));
    r.branch.clear();
    assert_eq!(
        r.into_action(),
        NoticeAction::MergeRequest {
            url: concat!(
                "https://gitlab.com/me/app/-/merge_requests/new",
                "?merge_request%5Bsource_branch%5D=fix%2Fa%2Bb",
            )
            .into(),
            existing: false,
        }
    );

    let mut github = fixture(true);
    github.api = false;
    github.target = github.project.clone();
    assert!(matches!(github.into_action(), NoticeAction::Review(_)));
}

#[test]
fn target_priority_and_offline_fallback() {
    let mut r = fixture(false);
    r.target = r.project.clone();
    r.choose_target(Some("team/app:stable"), Some("parent"));
    assert_eq!(r.destination(), "team/app:stable");
    mock(vec![("projects/team%2Fapp", None, r#"{"id":42}"#)]);
    assert!(
        r.browser_fork()
            .unwrap()
            .ends_with("target_project_id%5D=42")
    );
    done();
    let mut r = fixture(false);
    r.target = r.project.clone();
    r.api = false;
    r.choose_target(Some("team/app:stable"), Some("parent"));
    assert_eq!(r.destination(), "me/app:parent");
    r.choose_target(Some("me/app:fix/a+b"), None);
    assert_eq!(r.destination(), "me/app:parent");
    r.choose_target(Some("me/app:release"), None);
    assert_eq!(r.destination(), "me/app:release");
}

#[test]
fn existing_mr_and_pipeline_are_scoped_to_source_project() {
    mock(vec![
        ("projects/me%2Fapp", None, r#"{"id":1}"#),
        (
            "projects/team%2Fapp/merge_requests?state=opened&scope=all&source_branch=fix%2Fa%2Bb&target_branch=dev",
            None,
            r#"[{"iid":4,"source_project_id":2},{"iid":5,"source_project_id":1}]"#,
        ),
        (
            "projects/team%2Fapp/merge_requests/5",
            None,
            r#"{"detailed_merge_status":"checking","head_pipeline":{"status":"running"}}"#,
        ),
    ]);
    let Reply::Link(_, _, url, status, false) = fixture(false).execute(5).unwrap() else {
        panic!()
    };
    assert_eq!(url, "https://gitlab.com/team/app/-/merge_requests/5");
    assert!(status.contains("CI running"));
    done();
}

#[test]
fn pushed_topic_discovers_a_non_default_target() {
    let mut r = fixture(true);
    mock(vec![
        (
            "repos/team/app/pulls?state=open&head=me%3Afix%2Fa%2Bb",
            None,
            r#"[{"number":12,"head":{"repo":{"full_name":"me/app"}},"base":{"ref":"release"}}]"#,
        ),
        ("repos/team/app/pulls/12", None, "{}"),
    ]);
    assert!(r.existing(true).unwrap().is_some());
    assert_eq!(r.branch, "release");
    done();
}
