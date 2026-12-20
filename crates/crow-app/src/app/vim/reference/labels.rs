//! 每个命令按其在编辑器中的用途归类。按键与模式来自 Vim 解析器的命令表。
use super::Group;
use crow_i18n::t;
use crow_vim::command::*;

pub(super) fn motion(value: Motion) -> (Group, &'static str) {
    match value {
        Motion::Left => (Group::Move, t!("vim-guide-motion-left")),
        Motion::Right => (Group::Move, t!("vim-guide-motion-right")),
        Motion::Backspace => (Group::Move, t!("vim-guide-motion-backspace")),
        Motion::Space => (Group::Move, t!("vim-guide-motion-space")),
        Motion::LineStart => (Group::Move, t!("vim-guide-motion-line-start")),
        Motion::FirstNonBlank => (Group::Move, t!("vim-guide-motion-first-non-blank")),
        Motion::LineEnd => (Group::Move, t!("vim-guide-motion-line-end")),
        Motion::LastNonBlank => (Group::Move, t!("vim-guide-motion-last-non-blank")),
        Motion::DisplayStart => (Group::Move, t!("vim-guide-motion-display-start")),
        Motion::DisplayFirstNonBlank => {
            (Group::Move, t!("vim-guide-motion-display-first-non-blank"))
        }
        Motion::DisplayEnd => (Group::Move, t!("vim-guide-motion-display-end")),
        Motion::DisplayLastNonBlank => (Group::Move, t!("vim-guide-motion-display-last-non-blank")),
        Motion::DisplayMiddle => (Group::Move, t!("vim-guide-motion-display-middle")),
        Motion::Column => (Group::Move, t!("vim-guide-motion-column")),
        Motion::FindForward => (Group::Search, t!("vim-guide-motion-find-forward")),
        Motion::FindBackward => (Group::Search, t!("vim-guide-motion-find-backward")),
        Motion::TillForward => (Group::Search, t!("vim-guide-motion-till-forward")),
        Motion::TillBackward => (Group::Search, t!("vim-guide-motion-till-backward")),
        Motion::RepeatFind => (Group::Search, t!("vim-guide-motion-repeat-find")),
        Motion::RepeatFindReverse => (Group::Search, t!("vim-guide-motion-repeat-find-reverse")),
        Motion::Up => (Group::Move, t!("vim-guide-motion-up")),
        Motion::Down => (Group::Move, t!("vim-guide-motion-down")),
        Motion::DisplayUp => (Group::Move, t!("vim-guide-motion-display-up")),
        Motion::DisplayDown => (Group::Move, t!("vim-guide-motion-display-down")),
        Motion::LineUp => (Group::Move, t!("vim-guide-motion-line-up")),
        Motion::LineDown => (Group::Move, t!("vim-guide-motion-line-down")),
        Motion::LineHere => (Group::Move, t!("vim-guide-motion-line-here")),
        Motion::FirstLine => (Group::Move, t!("vim-guide-motion-first-line")),
        Motion::LastLine => (Group::Move, t!("vim-guide-motion-last-line")),
        Motion::LastLineEnd => (Group::Move, t!("vim-guide-motion-last-line-end")),
        Motion::Percent => (Group::Move, t!("vim-guide-motion-percent")),
        Motion::WindowTop => (Group::Move, t!("vim-guide-motion-window-top")),
        Motion::WindowMiddle => (Group::Move, t!("vim-guide-motion-window-middle")),
        Motion::WindowBottom => (Group::Move, t!("vim-guide-motion-window-bottom")),
        Motion::WordForward => (Group::Move, t!("vim-guide-motion-word-forward")),
        Motion::BigWordForward => (Group::Move, t!("vim-guide-motion-big-word-forward")),
        Motion::WordBackward => (Group::Move, t!("vim-guide-motion-word-backward")),
        Motion::BigWordBackward => (Group::Move, t!("vim-guide-motion-big-word-backward")),
        Motion::WordEnd => (Group::Move, t!("vim-guide-motion-word-end")),
        Motion::BigWordEnd => (Group::Move, t!("vim-guide-motion-big-word-end")),
        Motion::WordEndBackward => (Group::Move, t!("vim-guide-motion-word-end-backward")),
        Motion::BigWordEndBackward => (Group::Move, t!("vim-guide-motion-big-word-end-backward")),
        Motion::SentenceBackward => (Group::Move, t!("vim-guide-motion-sentence-backward")),
        Motion::SentenceForward => (Group::Move, t!("vim-guide-motion-sentence-forward")),
        Motion::ParagraphBackward => (Group::Move, t!("vim-guide-motion-paragraph-backward")),
        Motion::ParagraphForward => (Group::Move, t!("vim-guide-motion-paragraph-forward")),
        Motion::SectionBackward => (Group::Move, t!("vim-guide-motion-section-backward")),
        Motion::SectionForward => (Group::Move, t!("vim-guide-motion-section-forward")),
        Motion::SectionEndBackward => (Group::Move, t!("vim-guide-motion-section-end-backward")),
        Motion::SectionEndForward => (Group::Move, t!("vim-guide-motion-section-end-forward")),
        Motion::UnmatchedParenBackward => {
            (Group::Move, t!("vim-guide-motion-unmatched-paren-backward"))
        }
        Motion::UnmatchedBraceBackward => {
            (Group::Move, t!("vim-guide-motion-unmatched-brace-backward"))
        }
        Motion::UnmatchedParenForward => {
            (Group::Move, t!("vim-guide-motion-unmatched-paren-forward"))
        }
        Motion::UnmatchedBraceForward => {
            (Group::Move, t!("vim-guide-motion-unmatched-brace-forward"))
        }
        Motion::SearchForward => (Group::Search, t!("vim-guide-motion-search-forward")),
        Motion::SearchBackward => (Group::Search, t!("vim-guide-motion-search-backward")),
        Motion::SearchNext => (Group::Search, t!("vim-guide-motion-search-next")),
        Motion::SearchPrevious => (Group::Search, t!("vim-guide-motion-search-previous")),
        Motion::SearchWordForward => (Group::Search, t!("vim-guide-motion-search-word-forward")),
        Motion::SearchWordBackward => (Group::Search, t!("vim-guide-motion-search-word-backward")),
        Motion::SearchPartForward => (Group::Search, t!("vim-guide-motion-search-part-forward")),
        Motion::SearchPartBackward => (Group::Search, t!("vim-guide-motion-search-part-backward")),
        Motion::Mark => (Group::Search, t!("vim-guide-motion-mark")),
        Motion::MarkLine => (Group::Search, t!("vim-guide-motion-mark-line")),
    }
}

pub(super) fn action(value: Action) -> (Group, &'static str) {
    match value {
        Action::Insert => (Group::Input, t!("vim-guide-action-insert")),
        Action::Append => (Group::Input, t!("vim-guide-action-append")),
        Action::InsertFirstNonBlank => {
            (Group::Input, t!("vim-guide-action-insert-first-non-blank"))
        }
        Action::InsertLineStart => (Group::Input, t!("vim-guide-action-insert-line-start")),
        Action::AppendLineEnd => (Group::Input, t!("vim-guide-action-append-line-end")),
        Action::InsertAtLast => (Group::Input, t!("vim-guide-action-insert-at-last")),
        Action::OpenBelow => (Group::Input, t!("vim-guide-action-open-below")),
        Action::OpenAbove => (Group::Input, t!("vim-guide-action-open-above")),
        Action::ReplaceChar => (Group::Edit, t!("vim-guide-action-replace-char")),
        Action::ToggleCaseChar => (Group::Edit, t!("vim-guide-action-toggle-case-char")),
        Action::PasteAfter => (Group::Copy, t!("vim-guide-action-paste-after")),
        Action::PasteBefore => (Group::Copy, t!("vim-guide-action-paste-before")),
        Action::PasteAfterMove => (Group::Copy, t!("vim-guide-action-paste-after-move")),
        Action::PasteBeforeMove => (Group::Copy, t!("vim-guide-action-paste-before-move")),
        Action::PasteIndented => (Group::Copy, t!("vim-guide-action-paste-indented")),
        Action::JoinLines => (Group::Edit, t!("vim-guide-action-join-lines")),
        Action::JoinLinesRaw => (Group::Edit, t!("vim-guide-action-join-lines-raw")),
        Action::Undo => (Group::History, t!("vim-guide-action-undo")),
        Action::Redo => (Group::History, t!("vim-guide-action-redo")),
        Action::Repeat => (Group::History, t!("vim-guide-action-repeat")),
        Action::Visual => (Group::Select, t!("vim-guide-action-visual")),
        Action::VisualLine => (Group::Select, t!("vim-guide-action-visual-line")),
        Action::Reselect => (Group::Select, t!("vim-guide-action-reselect")),
        Action::SwapAnchor => (Group::Select, t!("vim-guide-action-swap-anchor")),
        Action::Escape => (Group::Input, t!("vim-guide-action-escape")),
        Action::VisualBlock => (Group::Select, t!("vim-guide-action-visual-block")),
        Action::InsertSelection => (Group::Select, t!("vim-guide-action-insert-selection")),
        Action::AppendSelection => (Group::Select, t!("vim-guide-action-append-selection")),
        Action::SwapColumn => (Group::Select, t!("vim-guide-action-swap-column")),
        Action::Replace => (Group::Input, t!("vim-guide-action-replace")),
        Action::Increment => (Group::Edit, t!("vim-guide-action-increment")),
        Action::Decrement => (Group::Edit, t!("vim-guide-action-decrement")),
        Action::SetMark => (Group::Search, t!("vim-guide-action-set-mark")),
        Action::JumpBack => (Group::Search, t!("vim-guide-action-jump-back")),
        Action::JumpForward => (Group::Search, t!("vim-guide-action-jump-forward")),
        Action::ChangeOlder => (Group::Search, t!("vim-guide-action-change-older")),
        Action::ChangeNewer => (Group::Search, t!("vim-guide-action-change-newer")),
        Action::SelectNext => (Group::Search, t!("vim-guide-action-select-next")),
        Action::SelectPrevious => (Group::Search, t!("vim-guide-action-select-previous")),
        Action::Scroll(v) => scrolling(v),
        Action::Fold(v) => folding(v),
        Action::Interrupt => (Group::Input, t!("vim-guide-action-interrupt")),
        Action::InsertBackspace => (Group::Input, t!("vim-guide-action-insert-backspace")),
        Action::InsertDeleteWord => (Group::Input, t!("vim-guide-action-insert-delete-word")),
        Action::InsertDeleteLine => (Group::Input, t!("vim-guide-action-insert-delete-line")),
        Action::InsertIndent => (Group::Input, t!("vim-guide-action-insert-indent")),
        Action::InsertOutdent => (Group::Input, t!("vim-guide-action-insert-outdent")),
        Action::InsertRegister => (Group::Input, t!("vim-guide-action-insert-register")),
        Action::InsertNormal => (Group::Input, t!("vim-guide-action-insert-normal")),
        Action::InsertBelow => (Group::Input, t!("vim-guide-action-insert-below")),
        Action::InsertAbove => (Group::Input, t!("vim-guide-action-insert-above")),
        Action::CommandLine => (Group::Window, t!("vim-guide-action-command-line")),
        Action::Record => (Group::History, t!("vim-guide-action-record")),
        Action::Play => (Group::History, t!("vim-guide-action-play")),
        Action::RepeatSubstitute => (Group::Search, t!("vim-guide-action-repeat-substitute")),
        Action::RepeatSubstituteAll => {
            (Group::Search, t!("vim-guide-action-repeat-substitute-all"))
        }
        Action::Definition => (Group::Search, t!("vim-guide-action-definition")),
        Action::SearchFiles => (Group::Search, t!("vim-guide-action-search-files")),
        Action::OpenFile => (Group::Window, t!("vim-guide-action-open-file")),
        Action::TabNext => (Group::Window, t!("vim-guide-action-tab-next")),
        Action::TabPrevious => (Group::Window, t!("vim-guide-action-tab-previous")),
        Action::CharInfo => (Group::Window, t!("vim-guide-action-char-info")),
        Action::WriteQuit => (Group::Window, t!("vim-guide-action-write-quit")),
        Action::QuitForce => (Group::Window, t!("vim-guide-action-quit-force")),
        Action::DeleteSurround => (Group::Edit, t!("vim-guide-action-delete-surround")),
        Action::ChangeSurround(_) => (Group::Edit, t!("vim-guide-action-change-surround")),
        Action::Focus(v) => focusing(v),
        Action::Alternate => (Group::Window, t!("vim-guide-action-alternate")),
        Action::Later => (Group::Window, t!("vim-guide-action-later")),
        Action::ExMode => (Group::Window, t!("vim-guide-action-ex-mode")),
        Action::Keyword => (Group::Window, t!("vim-guide-action-keyword")),
        Action::UndoLine => (Group::History, t!("vim-guide-action-undo-line")),
    }
}

pub(super) fn operator(value: Operator) -> (Group, &'static str) {
    match value {
        Operator::Delete => (Group::Edit, t!("vim-guide-operator-delete")),
        Operator::Change => (Group::Edit, t!("vim-guide-operator-change")),
        Operator::Yank => (Group::Copy, t!("vim-guide-operator-yank")),
        Operator::Indent => (Group::Edit, t!("vim-guide-operator-indent")),
        Operator::Outdent => (Group::Edit, t!("vim-guide-operator-outdent")),
        Operator::ToggleCase => (Group::Edit, t!("vim-guide-operator-toggle-case")),
        Operator::Lowercase => (Group::Edit, t!("vim-guide-operator-lowercase")),
        Operator::Uppercase => (Group::Edit, t!("vim-guide-operator-uppercase")),
        Operator::Rot13 => (Group::Edit, t!("vim-guide-operator-rot13")),
        Operator::Join => (Group::Edit, t!("vim-guide-operator-join")),
        Operator::JoinRaw => (Group::Edit, t!("vim-guide-operator-join-raw")),
        Operator::Comment => (Group::Edit, t!("vim-guide-operator-comment")),
        Operator::Reindent => (Group::Edit, t!("vim-guide-operator-reindent")),
        Operator::Format => (Group::Edit, t!("vim-guide-operator-format")),
        Operator::Fold => (Group::View, t!("vim-guide-operator-fold")),
        Operator::Filter => (Group::Edit, t!("vim-guide-operator-filter")),
        Operator::Surround(_) => (Group::Edit, t!("vim-guide-operator-surround")),
    }
}

pub(super) fn scrolling(value: Scrolling) -> (Group, &'static str) {
    match value {
        Scrolling::LineDown => (Group::View, t!("vim-guide-scrolling-line-down")),
        Scrolling::LineUp => (Group::View, t!("vim-guide-scrolling-line-up")),
        Scrolling::HalfDown => (Group::View, t!("vim-guide-scrolling-half-down")),
        Scrolling::HalfUp => (Group::View, t!("vim-guide-scrolling-half-up")),
        Scrolling::PageDown => (Group::View, t!("vim-guide-scrolling-page-down")),
        Scrolling::PageUp => (Group::View, t!("vim-guide-scrolling-page-up")),
        Scrolling::Top => (Group::View, t!("vim-guide-scrolling-top")),
        Scrolling::TopStart => (Group::View, t!("vim-guide-scrolling-top-start")),
        Scrolling::Center => (Group::View, t!("vim-guide-scrolling-center")),
        Scrolling::CenterStart => (Group::View, t!("vim-guide-scrolling-center-start")),
        Scrolling::Bottom => (Group::View, t!("vim-guide-scrolling-bottom")),
        Scrolling::BottomStart => (Group::View, t!("vim-guide-scrolling-bottom-start")),
        Scrolling::Left => (Group::View, t!("vim-guide-scrolling-left")),
        Scrolling::Right => (Group::View, t!("vim-guide-scrolling-right")),
        Scrolling::HalfLeft => (Group::View, t!("vim-guide-scrolling-half-left")),
        Scrolling::HalfRight => (Group::View, t!("vim-guide-scrolling-half-right")),
        Scrolling::CaretStart => (Group::View, t!("vim-guide-scrolling-caret-start")),
        Scrolling::CaretEnd => (Group::View, t!("vim-guide-scrolling-caret-end")),
    }
}

pub(super) fn folding(value: Folding) -> (Group, &'static str) {
    match value {
        Folding::Open => (Group::View, t!("vim-guide-folding-open")),
        Folding::Close => (Group::View, t!("vim-guide-folding-close")),
        Folding::Toggle => (Group::View, t!("vim-guide-folding-toggle")),
        Folding::OpenTree => (Group::View, t!("vim-guide-folding-open-tree")),
        Folding::CloseTree => (Group::View, t!("vim-guide-folding-close-tree")),
        Folding::ToggleTree => (Group::View, t!("vim-guide-folding-toggle-tree")),
        Folding::OpenAll => (Group::View, t!("vim-guide-folding-open-all")),
        Folding::CloseAll => (Group::View, t!("vim-guide-folding-close-all")),
        Folding::Reveal => (Group::View, t!("vim-guide-folding-reveal")),
        Folding::Next => (Group::View, t!("vim-guide-folding-next")),
        Folding::Previous => (Group::View, t!("vim-guide-folding-previous")),
    }
}

pub(super) fn focusing(value: Focusing) -> (Group, &'static str) {
    match value {
        Focusing::Left => (Group::Window, t!("vim-guide-focusing-left")),
        Focusing::Right => (Group::Window, t!("vim-guide-focusing-right")),
        Focusing::Down => (Group::Window, t!("vim-guide-focusing-down")),
        Focusing::Up => (Group::Window, t!("vim-guide-focusing-up")),
        Focusing::Next => (Group::Window, t!("vim-guide-focusing-next")),
    }
}

pub(super) fn shape(value: Shape) -> (Group, &'static str) {
    match value {
        Shape::Word => (Group::Select, t!("vim-guide-shape-word")),
        Shape::BigWord => (Group::Select, t!("vim-guide-shape-big-word")),
        Shape::Sentence => (Group::Select, t!("vim-guide-shape-sentence")),
        Shape::Paragraph => (Group::Select, t!("vim-guide-shape-paragraph")),
        Shape::Paren => (Group::Select, t!("vim-guide-shape-paren")),
        Shape::Bracket => (Group::Select, t!("vim-guide-shape-bracket")),
        Shape::Brace => (Group::Select, t!("vim-guide-shape-brace")),
        Shape::Angle => (Group::Select, t!("vim-guide-shape-angle")),
        Shape::Tag => (Group::Select, t!("vim-guide-shape-tag")),
        Shape::DoubleQuote => (Group::Select, t!("vim-guide-shape-double-quote")),
        Shape::SingleQuote => (Group::Select, t!("vim-guide-shape-single-quote")),
        Shape::Backtick => (Group::Select, t!("vim-guide-shape-backtick")),
        Shape::NextMatch => (Group::Select, t!("vim-guide-shape-next-match")),
        Shape::PreviousMatch => (Group::Select, t!("vim-guide-shape-previous-match")),
        Shape::Indent => (Group::Select, t!("vim-guide-shape-indent")),
    }
}
