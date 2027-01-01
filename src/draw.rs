//! Drawing in Discord's style: its font and colours, and the few shapes cutecord's page, menus and dialogs are made of.
use std::cell::RefCell;
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Imaging::*,
        },
        System::Com::*,
        UI::Input::KeyboardAndMouse::*,
    },
};
use windows_numerics::{Matrix3x2, Vector2};

/// Vencord's picture for hidden channels, in a box of 120 x 90.
mod lock {
    pub const BOW: &str = "M83.7 65.31L36.3 65.31L36.3 23.71C36.3 10.621 46.911 0.01 60 0.01C73.089 0.01 83.7 10.621 83.7 23.71ZM49.21 52.41L70.79 52.41L70.79 23.71C70.79 17.751 65.959 12.92 60 12.92C54.041 12.92 49.21 17.751 49.21 23.71Z";
    pub const STAR: &str = "M9.13 17.87L12.52 16.68C12.877 16.555 13.116 16.218 13.116 15.84C13.116 15.462 12.877 15.125 12.52 15L9.13 13.82C8.871 13.732 8.668 13.529 8.58 13.27L7.4 9.88C7.275 9.523 6.938 9.284 6.56 9.284C6.182 9.284 5.845 9.523 5.72 9.88L4.53 13.27C4.443 13.526 4.244 13.728 3.99 13.82L0.59 15C0.233 15.125 -0.006 15.462 -0.006 15.84C-0.006 16.218 0.233 16.555 0.59 16.68L4 17.87C4.251 17.961 4.449 18.159 4.54 18.41L5.72 21.8C5.845 22.157 6.182 22.396 6.56 22.396C6.938 22.396 7.275 22.157 7.4 21.8L8.58 18.41C8.672 18.156 8.874 17.957 9.13 17.87Z";
    pub const SHINE: &str = "M43.24 15.61C45.366 11.236 49.11 7.862 53.68 6.2";
    pub const HOLE: &str = "M50.91 56L45.55 67.83C45.265 68.464 45.321 69.2 45.699 69.784C46.077 70.367 46.725 70.72 47.42 70.72L54.42 70.72C55.115 70.72 55.763 70.367 56.141 69.784C56.519 69.2 56.575 68.464 56.29 67.83Z";
    pub const CROSS: &str = "M108.454 19.083L108.454 19.083C109.012 18.524 109.918 18.524 110.476 19.083L111.487 20.094C112.046 20.652 112.046 21.558 111.487 22.116L111.487 22.116C110.929 22.675 110.023 22.675 109.465 22.116L108.454 21.105C107.895 20.547 107.895 19.641 108.454 19.083ZM116.545 27.183L116.545 27.183C117.103 26.624 118.009 26.624 118.567 27.183L119.578 28.194C120.137 28.752 120.137 29.658 119.578 30.216L119.578 30.216C119.02 30.775 118.114 30.775 117.556 30.216L116.545 29.205C115.986 28.647 115.986 27.741 116.545 27.183ZM119.578 19.084L119.578 19.084C120.136 19.643 120.136 20.548 119.578 21.107L118.567 22.118C118.008 22.676 117.103 22.676 116.544 22.118L116.544 22.118C115.986 21.559 115.986 20.654 116.544 20.095L117.556 19.084C118.114 18.526 119.019 18.526 119.578 19.084ZM111.487 27.184L111.487 27.184C112.045 27.743 112.045 28.648 111.487 29.207L110.476 30.218C109.917 30.776 109.012 30.776 108.453 30.218L108.453 30.218C107.895 29.659 107.895 28.754 108.453 28.195L109.465 27.184C110.023 26.626 110.928 26.626 111.487 27.184Z";
}

/// Glyphs of Windows' icon font.
pub const INFO: &str = "\u{E946}";
pub const CLOSE: &str = "\u{E711}";
pub const DOWN: &str = "\u{E70D}";
pub const RIGHT: &str = "\u{E76C}";
pub const DONE: &str = "\u{E73E}";

/// Vencord's icons, in a box of 24.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Svg {
    Cog,
    Info,
    Star(bool),
    Github,
    Website,
    Restart,
    Folder,
    Log,
    Raw,
    History,
    SilentMessage,
    Translate,
    Next,
    Eye,
    Pencil,
    Copy,
    Download,
    ImageVisible,
    ImageInvisible,
    Dismiss,
}
/// The cross on a notification.
const DISMISS_PATH: &str = "M18.4 4L12 10.4L5.6 4L4 5.6L10.4 12L4 18.4L5.6 20L12 13.6L18.4 20L20 18.4L13.6 12L20 5.6L18.4 4Z";
const COG_PATH: &str = "M10.56 1.1c-.46.05-.7.53-.64.98.18 1.16-.19 2.2-.98 2.53-.8.33-1.79-.15-2.49-1.1-.27-.36-.78-.52-1.14-.24-.77.59-1.45 1.27-2.04 2.04-.28.36-.12.87.24 1.14.96.7 1.43 1.7 1.1 2.49-.33.8-1.37 1.16-2.53.98-.45-.07-.93.18-.99.64a11.1 11.1 0 0 0 0 2.88c.06.46.54.7.99.64 1.16-.18 2.2.19 2.53.98.33.8-.14 1.79-1.1 2.49-.36.27-.52.78-.24 1.14.59.77 1.27 1.45 2.04 2.04.36.28.87.12 1.14-.24.7-.95 1.7-1.43 2.49-1.1.8.33 1.16 1.37.98 2.53-.07.45.18.93.64.99a11.1 11.1 0 0 0 2.88 0c.46-.06.7-.54.64-.99-.18-1.16.19-2.2.98-2.53.8-.33 1.79.14 2.49 1.1.27.36.78.52 1.14.24.77-.59 1.45-1.27 2.04-2.04.28-.36.12-.87-.24-1.14-.96-.7-1.43-1.7-1.1-2.49.33-.8 1.37-1.16 2.53-.98.45.07.93-.18.99-.64a11.1 11.1 0 0 0 0-2.88c-.06-.46-.54-.7-.99-.64-1.16.18-2.2-.19-2.53-.98-.33-.8.14-1.79 1.1-2.49.36-.27.52-.78.24-1.14a11.07 11.07 0 0 0-2.04-2.04c-.36-.28-.87-.12-1.14.24-.7.96-1.7 1.43-2.49 1.1-.8-.33-1.16-1.37-.98-2.53.07-.45-.18-.93-.64-.99a11.1 11.1 0 0 0-2.88 0ZM16 12a4 4 0 1 1-8 0 4 4 0 0 1 8 0Z";
const NEXT_PATH: &str = "M9.3 5.3a1 1 0 0 0 0 1.4l5.29 5.3-5.3 5.3a1 1 0 1 0 1.42 1.4l6-6a1 1 0 0 0 0-1.4l-6-6a1 1 0 0 0-1.42 0Z";
const RAW_PATH: &str = "M12.9297 3.25007C12.7343 3.05261 12.4154 3.05226 12.2196 3.24928L11.5746 3.89824C11.3811 4.09297 11.3808 4.40733 11.5739 4.60245L16.5685 9.64824C16.7614 9.84309 16.7614 10.1569 16.5685 10.3517L11.5739 15.3975C11.3808 15.5927 11.3811 15.907 11.5746 16.1017L12.2196 16.7507C12.4154 16.9477 12.7343 16.9474 12.9297 16.7499L19.2604 10.3517C19.4532 10.1568 19.4532 9.84314 19.2604 9.64832L12.9297 3.25007Z M8.42616 4.60245C8.6193 4.40733 8.61898 4.09297 8.42545 3.89824L7.78047 3.24928C7.58466 3.05226 7.26578 3.05261 7.07041 3.25007L0.739669 9.64832C0.5469 9.84314 0.546901 10.1568 0.739669 10.3517L7.07041 16.7499C7.26578 16.9474 7.58465 16.9477 7.78047 16.7507L8.42545 16.1017C8.61898 15.907 8.6193 15.5927 8.42616 15.3975L3.43155 10.3517C3.23869 10.1569 3.23869 9.84309 3.43155 9.64824L8.42616 4.60245Z";
const INFO_PATH: &str = "M23 12a11 11 0 1 1-22 0 11 11 0 0 1 22 0Zm-9.5-4.75a1.25 1.25 0 1 1-2.5 0 1.25 1.25 0 0 1 2.5 0Zm-.77 3.96a1 1 0 1 0-1.96-.42l-1.04 4.86a2.77 2.77 0 0 0 4.31 2.83l.24-.17a1 1 0 1 0-1.16-1.62l-.24.17a.77.77 0 0 1-1.2-.79l1.05-4.86Z";
const STAR_PATH: &str = "M10.81 2.86c.38-1.15 2-1.15 2.38 0l1.89 5.83h6.12c1.2 0 1.71 1.54.73 2.25l-4.95 3.6 1.9 5.82a1.25 1.25 0 0 1-1.93 1.4L12 18.16l-4.95 3.6c-.98.7-2.3-.25-1.92-1.4l1.89-5.82-4.95-3.6a1.25 1.25 0 0 1 .73-2.25h6.12l1.9-5.83Z";
const LINE_STAR_PATH: &str = "M2.07 10.94a1.25 1.25 0 0 1 .73-2.25h6.12l1.9-5.83c.37-1.15 2-1.15 2.37 0l1.89 5.83h6.12c1.2 0 1.71 1.54.73 2.25l-4.95 3.6 1.9 5.82a1.25 1.25 0 0 1-1.93 1.4L12 18.16l-4.95 3.6c-.98.7-2.3-.25-1.92-1.4l1.89-5.82-4.95-3.6Zm11.55-.25h5.26l-4.25 3.09 1.62 5-4.25-3.1-4.25 3.1 1.62-5-4.25-3.1h5.26l1.62-5 1.62 5Z";
const GITHUB_PATH: &str = "M12 0C5.37 0 0 5.37 0 12c0 5.3 3.438 9.8 8.205 11.385.6.11.82-.26.82-.577v-2.17c-3.338.726-4.042-1.61-4.042-1.61-.546-1.387-1.333-1.757-1.333-1.757-1.09-.745.083-.73.083-.73 1.205.084 1.84 1.237 1.84 1.237 1.07 1.835 2.807 1.305 3.492.998.108-.775.42-1.305.763-1.605-2.665-.3-5.466-1.332-5.466-5.93 0-1.31.467-2.38 1.235-3.22-.123-.303-.535-1.523.117-3.176 0 0 1.008-.322 3.3 1.23.957-.266 1.98-.398 3-.403 1.02.005 2.043.137 3 .403 2.29-1.552 3.297-1.23 3.297-1.23.653 1.653.24 2.873.118 3.176.77.84 1.233 1.91 1.233 3.22 0 4.61-2.803 5.625-5.475 5.92.43.37.823 1.102.823 2.222v3.293c0 .32.218.694.825.577C20.565 21.797 24 17.298 24 12c0-6.63-5.37-12-12-12z";
const WEBSITE_PATH: &str = "M12 2C6.486 2 2 6.486 2 12s4.486 10 10 10 10-4.486 10-10S17.514 2 12 2zM4 12c0-.899.156-1.762.431-2.569L6 11l2 2v2l2 2 1 1v1.931C7.061 19.436 4 16.072 4 12zm14.33 4.873C17.677 16.347 16.687 16 16 16v-1a2 2 0 0 0-2-2h-4v-3a2 2 0 0 0 2-2V7h1a2 2 0 0 0 2-2v-.411C17.928 5.778 20 8.65 20 12a7.947 7.947 0 0 1-1.67 4.873z";
const RESTART_PATH: &str = "M4 12a8 8 0 0 1 14.93-4H15a1 1 0 1 0 0 2h6a1 1 0 0 0 1-1V3a1 1 0 1 0-2 0v3a9.98 9.98 0 0 0-18 6 10 10 0 0 0 16.29 7.78 1 1 0 0 0-1.26-1.56A8 8 0 0 1 4 12Z";
const FOLDER_PATH: &str = "M2 5a3 3 0 0 1 3-3h3.93a2 2 0 0 1 1.66.9L12 5h7a3 3 0 0 1 3 3v11a3 3 0 0 1-3 3H5a3 3 0 0 1-3-3V5Z";
const LOG_PATH: &str = "M3.11 8H6v10.82c0 .86.37 1.68 1 2.27.46.43 1.02.71 1.63.84A1 1 0 0 0 9 22h10a4 4 0 0 0 4-4v-1a2 2 0 0 0-2-2h-1V5a3 3 0 0 0-3-3H4.67c-.87 0-1.7.32-2.34.9-.63.6-1 1.42-1 2.28 0 .71.3 1.35.52 1.75a5.35 5.35 0 0 0 .48.7l.01.01h.01L3.11 7l-.76.65a1 1 0 0 0 .76.35Zm1.56-4c-.38 0-.72.14-.97.37-.24.23-.37.52-.37.81a1.69 1.69 0 0 0 .3.82H6v-.83c0-.29-.13-.58-.37-.8C5.4 4.14 5.04 4 4.67 4Zm5 13a3.58 3.58 0 0 1 0 3H19a2 2 0 0 0 2-2v-1H9.66ZM3.86 6.35ZM11 8a1 1 0 1 0 0 2h5a1 1 0 1 0 0-2h-5Zm-1 5a1 1 0 0 1 1-1h5a1 1 0 1 1 0 2h-5a1 1 0 0 1-1-1Z";
const EYE_PATH: &str = "M22.89 11.7c.07.2.07.4 0 .6C22.27 13.9 19.1 21 12 21c-7.11 0-10.27-7.11-10.89-8.7a.83.83 0 0 1 0-.6C1.73 10.1 4.9 3 12 3c7.11 0 10.27 7.11 10.89 8.7Zm-4.5-3.62A15.11 15.11 0 0 1 20.85 12c-.38.88-1.18 2.47-2.46 3.92C16.87 17.62 14.8 19 12 19c-2.8 0-4.87-1.38-6.39-3.08A15.11 15.11 0 0 1 3.15 12c.38-.88 1.18-2.47 2.46-3.92C7.13 6.38 9.2 5 12 5c2.8 0 4.87 1.38 6.39 3.08ZM15.56 11.77c.2-.1.44.02.44.23a4 4 0 1 1-4-4c.21 0 .33.25.23.44a2.5 2.5 0 0 0 3.32 3.32Z";
const PENCIL_PATH: &str = "m13.96 5.46 4.58 4.58a1 1 0 0 0 1.42 0l1.38-1.38a2 2 0 0 0 0-2.82l-3.18-3.18a2 2 0 0 0-2.82 0l-1.38 1.38a1 1 0 0 0 0 1.42ZM2.11 20.16l.73-4.22a3 3 0 0 1 .83-1.61l7.87-7.87a1 1 0 0 1 1.42 0l4.58 4.58a1 1 0 0 1 0 1.42l-7.87 7.87a3 3 0 0 1-1.6.83l-4.23.73a1.5 1.5 0 0 1-1.73-1.73Z";
const COPY_PATH: &str = "M3 16a1 1 0 0 1-1-1v-5a8 8 0 0 1 8-8h5a1 1 0 0 1 1 1v.5a.5.5 0 0 1-.5.5H10a6 6 0 0 0-6 6v5.5a.5.5 0 0 1-.5.5H3Z M6 18a4 4 0 0 0 4 4h8a4 4 0 0 0 4-4v-4h-3a5 5 0 0 1-5-5V6h-4a4 4 0 0 0-4 4v8Z M21.73 12a3 3 0 0 0-.6-.88l-4.25-4.24a3 3 0 0 0-.88-.61V9a3 3 0 0 0 3 3h2.73Z";
const DOWNLOAD_PATH: &str = "M12 2a1 1 0 0 1 1 1v10.59l3.3-3.3a1 1 0 1 1 1.4 1.42l-5 5a1 1 0 0 1-1.4 0l-5-5a1 1 0 1 1 1.4-1.42l3.3 3.3V3a1 1 0 0 1 1-1ZM3 20a1 1 0 1 0 0 2h18a1 1 0 1 0 0-2H3Z";
// Vencord's ImageVisible and ImageInvisible.
const IMAGE_VISIBLE: &str = "M5 21q-.825 0-1.413-.587Q3 19.825 3 19V5q0-.825.587-1.413Q4.175 3 5 3h14q.825 0 1.413.587Q21 4.175 21 5v14q0 .825-.587 1.413Q19.825 21 19 21Zm0-2h14V5H5v14Zm1-2h12l-3.75-5-3 4L9 13Zm-1 2V5v14Z";
const IMAGE_INVISIBLE: &str = "m21 18.15-2-2V5H7.85l-2-2H19q.825 0 1.413.587Q21 4.175 21 5Zm-1.2 4.45L18.2 21H5q-.825 0-1.413-.587Q3 19.825 3 19V5.8L1.4 4.2l1.4-1.4 18.4 18.4ZM6 17l3-4 2.25 3 .825-1.1L5 7.825V19h11.175l-2-2Zm7.425-6.425ZM10.6 13.4Z";
impl Svg {
    fn path(self) -> &'static str {
        match self {
            Svg::Cog => COG_PATH,
            Svg::Info => INFO_PATH,
            Svg::Star(true) => STAR_PATH,
            Svg::Star(false) => LINE_STAR_PATH,
            Svg::Github => GITHUB_PATH,
            Svg::Website => WEBSITE_PATH,
            Svg::Restart => RESTART_PATH,
            Svg::Folder => FOLDER_PATH,
            Svg::Log => LOG_PATH,
            Svg::Raw => RAW_PATH,
            Svg::History => crate::shapes::HISTORY.4,
            Svg::SilentMessage => crate::chatbar::BELL_PATH,
            Svg::Translate => crate::shapes::TRANSLATE.4,
            Svg::Next => NEXT_PATH,
            Svg::Eye => EYE_PATH,
            Svg::Pencil => PENCIL_PATH,
            Svg::Copy => COPY_PATH,
            Svg::Download => DOWNLOAD_PATH,
            Svg::ImageVisible => IMAGE_VISIBLE,
            Svg::ImageInvisible => IMAGE_INVISIBLE,
            Svg::Dismiss => DISMISS_PATH,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Act {
    Plugin(&'static str),
    Option(&'static str),
    Restart,
    OpenFile,
    OpenFolder,
    CheckUpdates,
    /// Takes a notification out of the log, and all of them.
    Unlog(u64),
    ClearLog,
    Source,
    Export,
    Import,
    CopyReport,
    Retry,
    /// Opens a plugin's dialog; closes it.
    Details(&'static str),
    Close,
    /// Opens Translate's window.
    Languages,
    /// Opens a dropdown; picks entry n of the open one.
    Choose(&'static str),
    FilterMenu,
    Pick(usize),
    TagMenu,
    Edit(Key),
    Website(&'static str),
    Favorite(&'static str),
    /// A plugin that can't be turned off.
    Required(&'static str),
    Slide(&'static str),
    /// TextReplace: a new rule, of the kind with regular expressions or not; delete; open or close, or drag.
    AddRule(bool),
    DropRule(usize),
    Rule(usize),
    /// In cutecord's menus and dialogs: a menu entry; button n.
    Tool(crate::tools::Do),
    Press(usize),
    /// Shows a spoiler.
    Reveal(usize),
    /// Says when a hidden channel was made.
    When,
    /// Tab n of a dialog; one of its pictures, larger.
    Tab(usize),
    View(usize),
    /// Somebody's profile; what else an author of a plugin made, and Vencord's sources.
    Profile(u64),
    Author(&'static str),
    Vencord,
    /// The site and the GitHub account of the author whose window is open.
    Site,
    Github,
}
/// A text field.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    /// What a message says, over several lines.
    Message,
    Search,
    Option(&'static str),
    Rule(usize, u8),
    /// TextReplace: what to try the rules on, and the search for one.
    Try,
    Find(bool),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Ink {
    Text,
    Muted,
    Link,
    /// Only there while it's pointed at.
    Hovered,
    /// Discord's red, for what can't be undone.
    Danger,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Shape {
    Text(Ink),
    Card,
    /// A card that's pointed at.
    Raised,
    Warning,
    Chip,
    /// The button on a bar at the top.
    Outline,
    Line,
    Switch(bool),
    Check(bool),
    Button(bool),
    Icon,
    Field(Key),
    Code,
    /// A red and a yellow button; a pill with an icon; the badge of new plugins; an icon, and one on a round background.
    Danger,
    Idle,
    Pill(Svg),
    New,
    Svg(Svg),
    DangerIcon(Svg),
    Round(Svg),
    /// Something to slide along `n` steps, at step `.1`. / Where a dragged rule goes.
    Slider(usize, usize),
    Drop,
    /// Picture n, with rounded corners.
    Image(usize, f32),
    Select,
    Entry(bool),
    /// A server without an icon: what its name starts with.
    Acronym,
    /// The line under an open tab; something to click without a look of its own.
    Mark,
    Hit,
    /// A link's underline while it's pointed at. / A quote's line.
    Under,
    Quote,
    Blank,
    /// The same, for a row that's lighter when it's pointed at.
    Lit,
    /// The lock on a hidden channel's page. / A round picture's stand-in with the first letter of a name. / A tag with fully round ends.
    Lock,
    Initial,
    Tag,
    /// What's behind an author's name.
    Plate,
    /// A dot, and text, each in its colour.
    Dot([f32; 3]),
    /// Somebody who's only there on their phone.
    Phone([f32; 3]),
    Tint([f32; 3]),
}
pub struct Item {
    pub shape: Shape,
    pub act: Option<Act>,
    pub layout: Option<IDWriteTextLayout>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub dim: bool,
    /// How parts of its text look.
    pub marks: Vec<(usize, usize, Tint)>,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Tint {
    Link,
    Mention(Option<[f32; 3]>),
    Code,
    Time,
    /// A spoiler that was opened, and one that wasn't.
    Seen,
    Unseen,
    /// The place of a picture.
    Empty,
}
impl Item {
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// Things that scroll together: the page, or the dialog on top of it.
#[derive(Default)]
pub struct Layer {
    pub items: Vec<Item>,
    pub height: f32,
    pub scroll: f32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub view: f32,
}
impl Layer {
    pub fn end(&self) -> f32 {
        (self.height - self.view).max(0.)
    }
    pub fn thumb(&self) -> Option<(f32, f32)> {
        (self.height > self.view + 1.).then(|| {
            let h = (self.view * self.view / self.height).max(40.);
            (self.y + 4. + self.scroll / self.end() * (self.view - 8. - h), h)
        })
    }
}

/// The text being edited, in UTF-16 like Windows counts it. `shift`: how far it's scrolled, down if it has lines.
pub struct Edit {
    pub key: Key,
    pub text: Vec<u16>,
    pub at: usize,
    pub from: usize,
    pub shift: f32,
}
impl Edit {
    pub fn span(&self) -> (usize, usize) {
        (self.at.min(self.from), self.at.max(self.from))
    }
    pub fn put(&mut self, t: &[u16]) {
        let (a, b) = self.span();
        self.text.splice(a..b, t.iter().copied());
        (self.at, self.from) = (a + t.len(), a + t.len())
    }
    /// The next place to the left or right, never inside an emoji.
    pub fn step(&self, right: bool) -> usize {
        let low = |i: usize| self.text.get(i).is_some_and(|c| (0xdc00..0xe000).contains(c));
        if right {
            let n = (self.at + 1).min(self.text.len());
            if low(n) {
                n + 1
            } else {
                n
            }
        } else {
            let n = self.at.saturating_sub(1);
            if n > 0 && low(n) {
                n - 1
            } else {
                n
            }
        }
    }
    pub fn go(&mut self, to: usize, shift: bool) {
        self.at = to;
        if !shift {
            self.from = to
        }
    }
    pub fn text(&self) -> String {
        String::from_utf16_lossy(&self.text)
    }
    /// Keep one bullet per UTF-16 position so the caret and selection still line up.
    pub fn displayed(&self) -> String {
        if matches!(self.key, Key::Option("deepl_api_key" | "kagi_session")) {
            "\u{2022}".repeat(self.text.len())
        } else {
            self.text()
        }
    }
    /// A key everybody knows from text fields. Whether the text changed, or None if it's another key.
    pub fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Option<bool> {
        match k {
            VK_LEFT => {
                let t = if self.at != self.from && !shift { self.span().0 } else { self.step(false) };
                self.go(t, shift)
            }
            VK_RIGHT => {
                let t = if self.at != self.from && !shift { self.span().1 } else { self.step(true) };
                self.go(t, shift)
            }
            VK_HOME => self.go(0, shift),
            VK_END => self.go(self.text.len(), shift),
            VK_BACK | VK_DELETE => {
                if self.at == self.from {
                    self.from = self.step(k == VK_DELETE)
                }
                self.put(&[]);
                return Some(true);
            }
            VK_A if ctrl => (self.from, self.at) = (0, self.text.len()),
            VK_C | VK_X if ctrl => {
                if matches!(self.key, Key::Option("deepl_api_key" | "kagi_session")) {
                    return Some(false);
                }
                let (a, b) = self.span();
                if a != b {
                    crate::win::copy(&String::from_utf16_lossy(&self.text[a..b]));
                    if k == VK_X {
                        self.put(&[]);
                        return Some(true);
                    }
                }
            }
            VK_V if ctrl => {
                if let Some(t) = crate::win::paste() {
                    self.put(&wide(&if self.key == Key::Message { t.replace("\r\n", "\n") } else { t.replace(['\r', '\n'], " ") }));
                    return Some(true);
                }
            }
            _ => return None,
        }
        Some(false)
    }
}

pub fn col(c: [f32; 3], a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c[0], g: c[1], b: c[2], a }
}
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }
}
pub fn round(x: f32, y: f32, w: f32, h: f32, r: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT { rect: rect(x, y, w, h), radiusX: r, radiusY: r }
}
pub fn wide(t: &str) -> Vec<u16> {
    t.encode_utf16().collect()
}

/// Discord's font, straight from the installed client. Without it, Windows' own is used.
fn fonts(dw: &IDWriteFactory, files: &[Vec<u8>]) -> Result<IDWriteFontCollection> {
    unsafe {
        if files.is_empty() {
            return Err(E_FAIL.into());
        }
        let f: IDWriteFactory5 = dw.cast()?;
        let loader = f.CreateInMemoryFontFileLoader()?;
        f.RegisterFontFileLoader(&loader)?;
        let set = f.CreateFontSetBuilder()?;
        // The factory outlives this page, and the loader copies the data.
        for b in files {
            set.AddFontFile(&loader.CreateInMemoryFontFileReference(&f, b.as_ptr() as _, b.len() as u32, None)?)?;
        }
        f.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)?.cast()
    }
}

/// On the knob of a switch, in a box of 20.
const TICK: [&str; 2] = [
    "M7.89561 14.8538L6.30462 13.2629L14.3099 5.25755L15.9009 6.84854L7.89561 14.8538Z",
    "M4.08643 11.0903L5.67742 9.49929L9.4485 13.2704L7.85751 14.8614L4.08643 11.0903Z",
];
const CROSS: [&str; 2] = [
    "M5.13231 6.72963L6.7233 5.13864L14.855 13.2704L13.264 14.8614L5.13231 6.72963Z",
    "M13.2704 5.13864L14.8614 6.72963L6.72963 14.8614L5.13864 13.2704L13.2704 5.13864Z",
];

/// An SVG path's commands, one for every set of numbers they take.
fn commands(path: &str) -> Vec<(char, Vec<f32>)> {
    let (mut out, mut c, b, mut i) = (vec![], 'M', path.as_bytes(), 0);
    let mut n: Vec<f32> = vec![];
    while i < b.len() {
        if b[i].is_ascii_alphabetic() {
            c = b[i] as char;
            i += 1;
            n.clear();
            if matches!(c, 'Z' | 'z') {
                out.push((c, vec![]))
            }
            continue;
        }
        if !matches!(b[i], b'0'..=b'9' | b'.' | b'-') {
            i += 1;
            continue;
        }
        let from = i;
        // An arc's fourth and fifth number are single digits, often without anything between them.
        if matches!(c, 'A' | 'a') && matches!(n.len(), 3 | 4) {
            i += 1
        } else {
            let mut dot = b[i] == b'.';
            i += 1;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.' && !dot) {
                dot |= b[i] == b'.';
                i += 1
            }
        }
        n.push(path[from..i].parse().unwrap_or(0.));
        let takes = match c.to_ascii_uppercase() {
            'H' | 'V' => 1,
            'C' => 6,
            'S' | 'Q' => 4,
            'A' => 7,
            _ => 2,
        };
        if n.len() == takes {
            out.push((c, std::mem::take(&mut n)));
            c = match c {
                'M' => 'L',
                'm' => 'l',
                c => c,
            }
        }
    }
    out
}

#[test]
fn translate_icon_has_both_characters_and_an_open_counter() {
    let d = Draw::new(&[]).unwrap();
    let shape = d.outline(Svg::Translate.path()).unwrap();
    let at = |x, y| unsafe { shape.FillContainsPoint(Vector2 { X: x, Y: y }, None, 0.1).unwrap().as_bool() };
    assert!(at(9., 3.) && at(9., 12.) && at(17., 18.) && !at(17., 16.));
}

#[test]
fn editing_translation_keys_never_displays_their_contents() {
    let mut e = Edit { key: Key::Search, text: wide("abc"), at: 3, from: 0, shift: 0. };
    assert_eq!(e.displayed(), "abc");
    for key in ["deepl_api_key", "kagi_session"] {
        e.key = Key::Option(key);
        assert_eq!(e.displayed(), "\u{2022}\u{2022}\u{2022}");
        assert_eq!(e.text(), "abc");
    }
}

#[test]
fn embed_icons_have_a_frame_and_a_slash_only_when_hidden() {
    let d = Draw::new(&[]).unwrap();
    for icon in [Svg::ImageVisible, Svg::ImageInvisible] {
        let shape = d.outline(icon.path()).unwrap();
        let at = |x, y| unsafe { shape.FillContainsPoint(Vector2 { X: x, Y: y }, None, 0.1).unwrap().as_bool() };
        assert!(at(4., 10.) && at(15., 4.) && !at(11., 8.));
        assert_eq!(at(11., 12.4), icon == Svg::ImageInvisible);
    }
}

/// A decoded picture: size, and premultiplied BGRA.
#[derive(Clone)]
pub struct Picture {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}
impl Picture {
    #[cfg(test)]
    pub fn blank() -> Self {
        Self { w: 1, h: 1, px: vec![255; 4] }
    }
    /// Any format Windows knows, scaled down to at most `max` pixels a side. Of an animation, the first frame.
    pub fn decode(data: &[u8], max: u32) -> Result<Self> {
        Self::frame(data, 0, max)
    }
    pub fn frame(data: &[u8], n: u32, max: u32) -> Result<Self> {
        unsafe {
            let wic = imaging()?;
            let s = wic.CreateStream()?;
            s.InitializeFromMemory(data)?;
            let f = wic.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(n)?;
            let (mut w, mut h) = (0, 0);
            f.GetSize(&mut w, &mut h)?;
            if w == 0 || h == 0 {
                return Err(E_FAIL.into());
            }
            let k = (max as f32 / w.max(h) as f32).min(1.);
            Self::sized(&wic, &f, ((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1))
        }
    }
    /// The same picture in another size.
    pub fn scaled(&self, w: u32, h: u32) -> Result<Self> {
        if (w, h) == (self.w, self.h) {
            return Ok(self.clone());
        }
        unsafe {
            let wic = imaging()?;
            let b = wic.CreateBitmapFromMemory(self.w, self.h, &GUID_WICPixelFormat32bppPBGRA, self.w * 4, &self.px)?;
            Self::sized(&wic, &b, w, h)
        }
    }
    unsafe fn sized(wic: &IWICImagingFactory, f: &IWICBitmapSource, w: u32, h: u32) -> Result<Self> {
        let small = wic.CreateBitmapScaler()?;
        small.Initialize(f, w, h, WICBitmapInterpolationModeFant)?;
        let c = wic.CreateFormatConverter()?;
        c.Initialize(&small, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0., WICBitmapPaletteTypeCustom)?;
        let mut px = vec![0; (w * h * 4) as usize];
        c.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
        Ok(Self { w, h, px })
    }
}
unsafe fn imaging() -> Result<IWICImagingFactory> {
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
}

/// What it takes to draw, for one window.
pub struct Draw {
    pub d2: ID2D1Factory,
    dw: IDWriteFactory,
    fluent: bool,
    fonts: Option<IDWriteFontCollection>,
    pub scale: f32,
    pub bg: [f32; 3],
    shapes: RefCell<std::collections::HashMap<*const u8, ID2D1PathGeometry>>,
    pictures: RefCell<Vec<(Picture, Option<ID2D1Bitmap>)>>,
}
impl Draw {
    pub fn new(files: &[Vec<u8>]) -> Result<Self> {
        unsafe {
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
            // Earlier Windows versions only have the MDL2 icons.
            let (mut system, mut found) = (None, BOOL::default());
            let _ = dw.GetSystemFontCollection(&mut system, false);
            if let Some(fonts) = system {
                let _ = fonts.FindFamilyName(w!("Segoe Fluent Icons"), &mut 0, &mut found);
            }
            Ok(Self {
                fluent: found.as_bool(),
                fonts: fonts(&dw, files).ok(),
                dw,
                d2: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                scale: 1.,
                bg: [0.125, 0.125, 0.141],
                shapes: Default::default(),
                pictures: Default::default(),
            })
        }
    }
    /// Another window on the same UI thread can reuse the fonts. Bitmaps belong to their own target.
    pub fn another(&self) -> Self {
        Self {
            d2: self.d2.clone(),
            dw: self.dw.clone(),
            fluent: self.fluent,
            fonts: self.fonts.clone(),
            scale: 1.,
            bg: [0.125, 0.125, 0.141],
            shapes: Default::default(),
            pictures: Default::default(),
        }
    }
    pub fn set_pictures(&self, p: Vec<Picture>) {
        *self.pictures.borrow_mut() = p.into_iter().map(|p| (p, None)).collect()
    }
    fn bitmap(&self, rt: &ID2D1RenderTarget, n: usize) -> Option<ID2D1Bitmap> {
        let mut all = self.pictures.borrow_mut();
        let (p, b) = all.get_mut(n)?;
        if b.is_none() {
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.,
                dpiY: 96.,
            };
            *b = unsafe { rt.CreateBitmap(D2D_SIZE_U { width: p.w, height: p.h }, Some(p.px.as_ptr() as _), p.w * 4, &props) }.ok();
        }
        b.clone()
    }
    /// Raw text: every character as wide as the next, broken anywhere.
    pub fn code(&self, t: &str, w: f32) -> Result<(IDWriteTextLayout, f32)> {
        unsafe {
            let f = self.dw.CreateTextFormat(
                w!("Consolas"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                14.,
                w!("en-us"),
            )?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
            f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, 18., 14.)?;
            let l = self.dw.CreateTextLayout(&wide(t), &f, w, 1e6)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m)?;
            Ok((l, m.height))
        }
    }

    /// `lines` 0 wraps freely, 1 never wraps; more than that ends in an ellipsis.
    pub fn text(&self, t: &str, size: f32, weight: i32, w: f32, lines: u32) -> Result<(IDWriteTextLayout, f32, f32)> {
        unsafe {
            let (family, fonts) = if size < 0. {
                (if self.fluent { w!("Segoe Fluent Icons") } else { w!("Segoe MDL2 Assets") }, None)
            } else if self.fonts.is_some() {
                (w!("gg sans"), self.fonts.as_ref())
            } else {
                (w!("Segoe UI Variable Text"), None)
            };
            let f = self.dw.CreateTextFormat(
                family,
                fonts,
                DWRITE_FONT_WEIGHT(weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size.abs(),
                w!("en-us"),
            )?;
            if lines == 1 {
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            }
            f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, size.abs() * 1.29, size.abs() * 1.01)?;
            if lines > 0 {
                f.SetTrimming(
                    &DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() },
                    &self.dw.CreateEllipsisTrimmingSign(&f)?,
                )?;
            }
            let l = self.dw.CreateTextLayout(&wide(t), &f, w.max(10.), if lines == 0 { 10_000. } else { size.abs() * 1.3 * lines as f32 })?;
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m)?;
            Ok((l, m.width, m.height))
        }
    }

    /// Text with formatting: `line` is how high its lines are.
    pub fn rich(&self, p: &crate::markdown::Part, size: f32, weight: i32, line: f32, w: f32) -> Result<(IDWriteTextLayout, f32, f32)> {
        use crate::markdown::*;
        unsafe {
            let (l, ..) = self.text(&p.text, size, weight, w, 0)?;
            l.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
            l.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, line * 0.5 + size * 0.36)?;
            for m in &p.marks {
                let r = DWRITE_TEXT_RANGE { startPosition: m.from as u32, length: (m.to - m.from) as u32 };
                if m.style & BOLD != 0 {
                    l.SetFontWeight(DWRITE_FONT_WEIGHT(700), r)?
                }
                if m.style & ITALIC != 0 {
                    l.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, r)?
                }
                if m.style & UNDER != 0 {
                    l.SetUnderline(true, r)?
                }
                if m.style & STRIKE != 0 {
                    l.SetStrikethrough(true, r)?
                }
                match m.paint {
                    Paint::Code => {
                        l.SetFontCollection(None, r)?;
                        l.SetFontFamilyName(w!("Consolas"), r)?;
                        l.SetFontSize(size * 0.85, r)?
                    }
                    Paint::Mention(_) => l.SetFontWeight(DWRITE_FONT_WEIGHT(if m.style & BOLD != 0 { 700 } else { 500 }), r)?,
                    // An em space as wide as Discord's emojis.
                    Paint::Emoji(_) => l.SetFontSize(size * 1.375, r)?,
                    _ => {}
                }
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m)?;
            Ok((l, m.width, m.height))
        }
    }

    /// One line whose digits all have the same width.
    pub fn digits(&self, t: &str, size: f32, weight: i32, w: f32) -> Result<(IDWriteTextLayout, f32, f32)> {
        let (l, ..) = self.text(t, size, weight, w, 1)?;
        unsafe {
            let y = self.dw.CreateTypography()?;
            y.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 })?;
            l.SetTypography(&y, DWRITE_TEXT_RANGE { startPosition: 0, length: t.encode_utf16().count() as u32 })?;
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m)?;
            Ok((l, m.width, m.height))
        }
    }

    /// An SVG path.
    pub fn outline(&self, path: &str) -> Result<ID2D1PathGeometry> {
        unsafe {
            let g = self.d2.CreatePathGeometry()?;
            let s = g.Open()?;
            // The parts of this one overlap; those of others are holes.
            s.SetFillMode(if path == crate::shapes::HISTORY.4 { D2D1_FILL_MODE_WINDING } else { D2D1_FILL_MODE_ALTERNATE });
            let (mut at, mut start, mut bend, mut open) = ([0f32; 2], [0f32; 2], None, false);
            for (c, n) in commands(path) {
                let rel = c.is_ascii_lowercase();
                let from = at;
                let p = |i: usize| if rel { [from[0] + n[i], from[1] + n[i + 1]] } else { [n[i], n[i + 1]] };
                let v = |p: [f32; 2]| Vector2 { X: p[0], Y: p[1] };
                let last = bend.take();
                if !open && !matches!(c, 'M' | 'm' | 'Z' | 'z') {
                    s.BeginFigure(v(at), D2D1_FIGURE_BEGIN_FILLED);
                    open = true
                }
                match c.to_ascii_uppercase() {
                    'M' => {
                        if open {
                            s.EndFigure(D2D1_FIGURE_END_CLOSED)
                        }
                        at = p(0);
                        start = at;
                        s.BeginFigure(v(at), D2D1_FIGURE_BEGIN_FILLED);
                        open = true
                    }
                    'L' => {
                        at = p(0);
                        s.AddLine(v(at))
                    }
                    'H' => {
                        at[0] = n[0] + if rel { at[0] } else { 0. };
                        s.AddLine(v(at))
                    }
                    'V' => {
                        at[1] = n[0] + if rel { at[1] } else { 0. };
                        s.AddLine(v(at))
                    }
                    'Q' => {
                        at = p(2);
                        s.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT { point1: v(p(0)), point2: v(at) })
                    }
                    'C' | 'S' => {
                        let (a, b, end) =
                            if n.len() == 6 { (p(0), p(2), p(4)) } else { (last.map_or(at, |l: [f32; 2]| [2. * at[0] - l[0], 2. * at[1] - l[1]]), p(0), p(2)) };
                        s.AddBezier(&D2D1_BEZIER_SEGMENT { point1: v(a), point2: v(b), point3: v(end) });
                        (at, bend) = (end, Some(b));
                    }
                    'A' => {
                        at = p(5);
                        s.AddArc(&D2D1_ARC_SEGMENT {
                            point: v(at),
                            size: D2D_SIZE_F { width: n[0], height: n[1] },
                            rotationAngle: n[2],
                            sweepDirection: if n[4] > 0. { D2D1_SWEEP_DIRECTION_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE },
                            arcSize: if n[3] > 0. { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                        })
                    }
                    _ => {
                        if std::mem::take(&mut open) {
                            s.EndFigure(D2D1_FIGURE_END_CLOSED)
                        }
                        at = start
                    }
                }
            }
            if open {
                s.EndFigure(if path.ends_with(['Z', 'z']) { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN })
            }
            s.Close()?;
            Ok(g)
        }
    }
    /// Fills an SVG path that's meant for a box of `of`, starting at `from`, into a box of `w`.
    fn svg(&self, rt: &ID2D1RenderTarget, path: &'static str, (from, of): (f32, f32), x: f32, y: f32, w: f32, b: &ID2D1SolidColorBrush) -> Result<()> {
        let kept = self.shapes.borrow().get(&path.as_ptr()).cloned();
        let g = match kept {
            Some(g) => g,
            None => {
                let g = self.outline(path)?;
                self.shapes.borrow_mut().insert(path.as_ptr(), g.clone());
                g
            }
        };
        let (mut old, k) = (Matrix3x2::default(), w / of);
        unsafe {
            rt.GetTransform(&mut old);
            rt.SetTransform(&Matrix3x2 { M11: k, M12: 0., M21: 0., M22: k, M31: x - from * k, M32: y - from * k });
            rt.FillGeometry(&g, b, None);
            rt.SetTransform(&old);
        }
        Ok(())
    }
    fn glyph(&self, rt: &ID2D1RenderTarget, i: Svg, x: f32, y: f32, w: f32, b: &ID2D1SolidColorBrush) -> Result<()> {
        self.svg(
            rt,
            i.path(),
            match i {
                Svg::Github => (-3., 30.),
                Svg::Raw => (0., 20.),
                _ => (0., 24.),
            },
            x,
            y,
            w,
            b,
        )?;
        // The clock hands, separate from the arrow in Discord's icon.
        if i == Svg::History {
            self.svg(rt, "M9.75 8a1.25 1.25 0 0 1 2.5 0v3.75H16a1.25 1.25 0 0 1 0 2.5h-5A1.25 1.25 0 0 1 9.75 13Z", (0., 24.), x, y, w, b)?
        }
        Ok(())
    }

    /// The lines of a message being edited.
    pub fn lines(&self, e: &Edit, w: f32) -> Result<(IDWriteTextLayout, f32)> {
        let (t, _, h) = self.text(&e.displayed(), 16., 400, w, 0)?;
        Ok((t, h))
    }

    /// Render a layer to pixels without a window or a screen capture.
    #[cfg(test)]
    pub fn snapshot(&self, l: &Layer) -> Result<Picture> {
        unsafe {
            let (w, h) = (l.w as u32, l.view as u32);
            let bmp = imaging()?.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
            let rt = self.d2.CreateWicBitmapRenderTarget(&bmp, &D2D1_RENDER_TARGET_PROPERTIES { dpiX: 96., dpiY: 96., ..Default::default() })?;
            rt.BeginDraw();
            rt.Clear(Some(&col(self.bg, 1.)));
            self.layer(&rt, l, None, None)?;
            rt.EndDraw(None, None)?;
            let mut px = vec![0; (w * h * 4) as usize];
            bmp.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
            Ok(Picture { w, h, px })
        }
    }

    pub fn light(&self) -> bool {
        self.bg.iter().sum::<f32>() > 1.5
    }
    /// The background of something that lies on top: a little lighter than the page.
    pub fn raised(&self, by: f32) -> [f32; 3] {
        if self.light() {
            [1.; 3]
        } else {
            self.bg.map(|c| c + by)
        }
    }
    pub fn panel(&self, rt: &ID2D1RenderTarget, l: &Layer, by: f32) -> Result<()> {
        let ink = if self.light() { [0.; 3] } else { [1.; 3] };
        let r = round(l.x + 0.5, l.y + 0.5, l.w - 1., l.view - 1., 8.);
        unsafe {
            rt.FillRoundedRectangle(&r, &rt.CreateSolidColorBrush(&col(self.raised(by), 1.), None)?);
            rt.DrawRoundedRectangle(&r, &rt.CreateSolidColorBrush(&col(ink, 0.12), None)?, 1., None);
        }
        Ok(())
    }
    pub fn layer(&self, rt: &ID2D1RenderTarget, l: &Layer, hover: Option<Act>, edit: Option<&Edit>) -> Result<()> {
        unsafe {
            let light = self.light();
            let ink = if light { [0.16, 0.16, 0.19] } else { [0.94, 0.94, 0.95] };
            let danger = [0.941, 0.278, 0.278];
            let brush = |c: [f32; 3], a: f32| rt.CreateSolidColorBrush(&col(c, a), None);
            let (blurple, link) = ([0.345, 0.396, 0.949], if light { [0., 0.4, 0.85] } else { [0.48, 0.66, 1.] });
            rt.PushAxisAlignedClip(&rect(l.x, l.y, l.w, l.view), D2D1_ANTIALIAS_MODE_ALIASED);
            for i in &l.items {
                let (x, y) = (l.x + i.x, l.y + i.y - l.scroll);
                if y + i.h < l.y || y > l.y + l.view {
                    continue;
                }
                let on = i.act.is_some() && i.act == hover;
                let fade = if i.dim { 0.6 } else { 1. };
                let put = |t: &IDWriteTextLayout, x: f32, y: f32, b: &ID2D1SolidColorBrush| {
                    rt.DrawTextLayout(Vector2 { X: x, Y: y }, t, b, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT)
                };
                // What's pointed at is a pixel higher and throws Discord's `elevation-high`.
                let shadow = |x: f32, y: f32, w: f32, h: f32| -> Result<()> {
                    let b = brush([0.; 3], 0.24 / 12.)?;
                    for n in 0..12 {
                        let by = 11. - 2. * n as f32;
                        rt.FillRoundedRectangle(&round(x - by, y + 12. - by, w + 2. * by, h + 2. * by, (8. + by).max(1.)), &b)
                    }
                    Ok(())
                };
                let size = |t: &IDWriteTextLayout| {
                    let mut m = DWRITE_TEXT_METRICS::default();
                    let _ = t.GetMetrics(&mut m);
                    (m.width, m.height)
                };
                match i.shape {
                    Shape::Line => rt.FillRectangle(&rect(x, y, i.w, 1.), &brush(ink, 0.10)?),
                    Shape::Text(k) => {
                        if let Some(t) = &i.layout {
                            for &(a, b, m) in &i.marks {
                                let (back, by, front) = match m {
                                    Tint::Link => (ink, 0., brush(link, fade)?),
                                    Tint::Mention(None) => (
                                        blurple,
                                        if light { 0.16 } else { 0.24 },
                                        brush(if light { [0.314, 0.361, 0.863] } else { [0.788, 0.804, 0.984] }, 1.)?,
                                    ),
                                    Tint::Mention(Some(c)) => (c, 0.1, brush(c, 1.)?),
                                    Tint::Code => ([0.; 3], if light { 0.06 } else { 0.25 }, brush(ink, 1.)?),
                                    Tint::Time => (ink, 0.08, brush(ink, 1.)?),
                                    Tint::Seen => (ink, 0.1, brush(ink, 1.)?),
                                    Tint::Unseen => (ink, 0., brush(ink, 0.)?),
                                    Tint::Empty => (ink, 0., brush(ink, 0.)?),
                                };
                                if by > 0. {
                                    for r in ranges(t, a, b) {
                                        rt.FillRoundedRectangle(&round(x + r.left, y + r.top + 1., r.width, r.height - 2., 3.), &brush(back, by)?)
                                    }
                                }
                                let _ = t.SetDrawingEffect(&front, DWRITE_TEXT_RANGE { startPosition: a as u32, length: (b - a) as u32 });
                            }
                            // Over the text, since emojis have colours of their own.
                            let hidden = i.marks.iter().filter(|m| m.2 == Tint::Unseen).flat_map(|m| ranges(t, m.0, m.1));
                            put(
                                t,
                                x,
                                y,
                                &match k {
                                    Ink::Text => brush(ink, fade)?,
                                    Ink::Muted => brush(ink, 0.7 * fade)?,
                                    Ink::Hovered => brush(ink, if on { 0.7 } else { 0. })?,
                                    Ink::Link => brush(link, fade)?,
                                    Ink::Danger => brush(danger, 1.)?,
                                },
                            );
                            for r in hidden {
                                rt.FillRoundedRectangle(
                                    &round(x + r.left, y + r.top + 1., r.width, r.height - 2., 3.),
                                    &brush([0, 1, 2].map(|n| ink[n] * 0.4 + self.bg[n] * 0.6), 1.)?,
                                )
                            }
                        }
                    }
                    Shape::Card | Shape::Warning | Shape::Raised => {
                        if i.shape == Shape::Raised {
                            shadow(x, y, i.w, i.h)?
                        }
                        let r = round(x + 0.5, y + 0.5, i.w - 1., i.h - 1., 8.);
                        rt.FillRoundedRectangle(
                            &r,
                            &if i.shape == Shape::Warning {
                                brush([0.94, 0.70, 0.2], 0.12)?
                            } else {
                                brush(self.raised(if on && matches!(i.act, Some(Act::Details(_))) { 0.05 } else { 0.022 }), 1.)?
                            },
                        );
                        rt.DrawRoundedRectangle(&r, &if i.shape == Shape::Warning { brush([0.94, 0.70, 0.2], 0.55)? } else { brush(ink, 0.08)? }, 1., None);
                    }
                    Shape::Chip => {
                        rt.DrawRoundedRectangle(&round(x + 0.5, y + 0.5, i.w - 1., i.h - 1., i.h / 2.), &brush(ink, 0.16)?, 1., None);
                        if let Some(t) = &i.layout {
                            let (tw, th) = size(t);
                            put(t, x + (i.w - tw) / 2., y + (i.h - th) / 2., &brush(ink, 0.85)?)
                        }
                    }
                    Shape::Outline => {
                        let r = round(x + 0.5, y + 0.5, i.w - 1., i.h - 1., 4.);
                        if on {
                            rt.FillRoundedRectangle(&r, &brush(ink, 1.)?)
                        }
                        rt.DrawRoundedRectangle(&r, &brush(ink, 1.)?, 1., None);
                        if let Some(t) = &i.layout {
                            let (tw, th) = size(t);
                            put(t, x + (i.w - tw) / 2., y + (i.h - th) / 2., &if on { brush(self.bg, 1.)? } else { brush(ink, 1.)? })
                        }
                    }
                    Shape::New => {
                        rt.FillRoundedRectangle(&round(x, y, i.w, i.h, 8.), &brush([0.929, 0.259, 0.271], 1.)?);
                        if let Some(t) = &i.layout {
                            let (tw, th) = size(t);
                            put(t, x + (i.w - tw) / 2., y + (i.h - th) / 2., &brush([1.; 3], 1.)?)
                        }
                    }
                    Shape::Danger | Shape::Idle => {
                        let c = if i.shape == Shape::Danger { [0.824, 0.176, 0.224] } else { [0.792, 0.588, 0.329] };
                        rt.FillRoundedRectangle(&round(x, y, i.w, i.h, 8.), &brush(c.map(|c| if on { c * 0.85 } else { c }), if i.dim { 0.5 } else { 1. })?);
                        if let Some(t) = &i.layout {
                            let (tw, th) = size(t);
                            put(t, x + (i.w - tw) / 2., y + (i.h - th) / 2., &brush([1.; 3], fade)?)
                        }
                    }
                    Shape::Pill(g) => {
                        let y = if on {
                            shadow(x, y - 1., i.w, i.h)?;
                            y - 1.
                        } else {
                            y
                        };
                        rt.FillRoundedRectangle(&round(x, y, i.w, i.h, 8.), &brush(ink, if on { 0.17 } else { 0.10 })?);
                        self.glyph(rt, g, x + 9., y + (i.h - 24.) / 2., 24., &brush(ink, 0.95)?)?;
                        if let Some(t) = &i.layout {
                            put(t, x + 41., y + (i.h - size(t).1) / 2., &brush(ink, 0.95)?)
                        }
                    }
                    Shape::DangerIcon(g) => self.glyph(rt, g, x, y, i.w, &brush(danger, fade)?)?,
                    Shape::Svg(g) => self.glyph(rt, g, x, y, i.w, &brush(ink, fade * if on { 1. } else { 0.6 })?)?,
                    Shape::Round(g) => {
                        let r = i.w / 2.;
                        rt.FillEllipse(
                            &D2D1_ELLIPSE { point: Vector2 { X: x + r, Y: y + r }, radiusX: r, radiusY: r },
                            &brush(if light { [0.89; 3] } else { [0.07; 3] }, 1.)?,
                        );
                        let c = if matches!(g, Svg::Star(true)) || on && matches!(g, Svg::Star(_)) { [0.984, 0.741, 0.137] } else { ink };
                        self.glyph(rt, g, x + 4., y + 4., i.w - 8., &brush(c, 1.)?)?;
                    }
                    Shape::Slider(n, now) => {
                        let (w, y) = (i.w, y + i.h / 2.);
                        let to = w * now as f32 / (n.max(2) - 1) as f32;
                        rt.FillRoundedRectangle(&round(x, y - 4., w, 8., 4.), &brush(ink, 0.22)?);
                        rt.FillRoundedRectangle(&round(x, y - 4., to, 8., 4.), &brush(blurple, 1.)?);
                        rt.FillRoundedRectangle(&round(x + to - 5., y - 12., 10., 24., 3.), &brush([1.; 3], 1.)?);
                        rt.DrawRoundedRectangle(&round(x + to - 5., y - 12., 10., 24., 3.), &brush([0.; 3], 0.2)?, 1., None);
                    }
                    Shape::Drop => rt.FillRoundedRectangle(&round(x, y, i.w, i.h, 1.), &brush(blurple, 1.)?),
                    Shape::Button(main) => {
                        rt.FillRoundedRectangle(
                            &round(x, y, i.w, i.h, 8.),
                            &if main {
                                brush(blurple.map(|c| if on { c * 0.85 } else { c }), if i.dim { 0.5 } else { 1. })?
                            } else {
                                brush(ink, if on { 0.17 } else { 0.10 })?
                            },
                        );
                        if let Some(t) = &i.layout {
                            let (tw, th) = size(t);
                            put(t, x + (i.w - tw) / 2., y + (i.h - th) / 2., &if main { brush([1.; 3], 1.)? } else { brush(ink, 1.)? })
                        }
                    }
                    Shape::Icon => {
                        if let Some(t) = &i.layout {
                            let (tw, th) = size(t);
                            put(t, x + (i.w - tw) / 2., y + (i.h - th) / 2., &brush(ink, if on { 1. } else { 0.6 })?)
                        }
                    }
                    Shape::Switch(v) => {
                        // Vencord's: a tick or a cross on the knob, in the colour around it.
                        let (r, fade) = (i.h / 2., if i.dim { 0.3 } else { 1. });
                        let back = if v { blurple } else { [0.502, 0.518, 0.557] };
                        let left = x + if v { 20. } else { 5. };
                        rt.FillRoundedRectangle(&round(x, y, i.w, i.h, r), &brush(back, fade)?);
                        rt.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: left + 10., Y: y + r }, radiusX: 10., radiusY: 10. }, &brush([1.; 3], fade)?);
                        for p in if v { TICK } else { CROSS } {
                            self.svg(rt, p, (0., 20.), left, y + 4., 20., &brush(back, fade)?)?
                        }
                    }
                    Shape::Check(v) => {
                        let r = round(x + 0.5, y + 0.5, i.w - 1., i.h - 1., 6.);
                        if v {
                            rt.FillRoundedRectangle(&r, &brush(blurple, 1.)?);
                            for p in TICK {
                                self.svg(rt, p, (0., 20.), x + (i.w - 20.) / 2., y + (i.h - 20.) / 2., 20., &brush([1.; 3], 1.)?)?
                            }
                        } else {
                            rt.DrawRoundedRectangle(&r, &brush(ink, if on { 0.45 } else { 0.3 })?, 1., None)
                        }
                    }
                    Shape::Acronym => {
                        rt.FillRoundedRectangle(&round(x, y, i.w, i.h, 16.), &brush(ink, 0.1)?);
                        if let Some(t) = &i.layout {
                            let (tw, th) = size(t);
                            put(t, x + (i.w - tw) / 2., y + (i.h - th) / 2., &brush(ink, 0.9)?)
                        }
                    }
                    Shape::Mark => rt.FillRectangle(&rect(x, y, i.w, i.h), &brush(ink, 1.)?),
                    Shape::Lit => {
                        if on {
                            rt.FillRoundedRectangle(&round(x, y, i.w, i.h, 8.), &brush(ink, 0.06)?)
                        }
                    }
                    Shape::Under => {
                        if on {
                            rt.FillRectangle(&rect(x, y + i.h - 3., i.w, 1.), &brush(link, 1.)?)
                        }
                    }
                    Shape::Blank => {}
                    Shape::Phone(c) => {
                        rt.FillRoundedRectangle(&round(x, y, i.w, i.h, 2.), &brush(c, 1.)?);
                        rt.FillRectangle(&rect(x + 2., y + 2.5, i.w - 4., i.h - 6.5), &brush(self.bg, 1.)?);
                        rt.FillRectangle(&rect(x + i.w / 2. - 1., y + i.h - 3., 2., 1.5), &brush(self.bg, 1.)?);
                    }
                    Shape::Quote => rt.FillRoundedRectangle(&round(x, y, i.w, i.h, i.w / 2.), &brush(ink, 0.2)?),
                    Shape::Hit => {
                        if on {
                            rt.FillRectangle(&rect(x + 12., y + i.h - 2., i.w - 24., 2.), &brush(ink, 0.6)?)
                        }
                    }
                    Shape::Dot(c) => rt.FillEllipse(
                        &D2D1_ELLIPSE { point: Vector2 { X: x + i.w / 2., Y: y + i.h / 2. }, radiusX: i.w / 3., radiusY: i.h / 3. },
                        &brush(c, 1.)?,
                    ),
                    Shape::Lock => {
                        let mut old = Matrix3x2::default();
                        rt.GetTransform(&mut old);
                        let k = i.w / 120.;
                        // Bézier curves and lines straight from the picture.
                        rt.SetTransform(&Matrix3x2 {
                            M11: k * old.M11,
                            M12: 0.,
                            M21: 0.,
                            M22: k * old.M22,
                            M31: x * old.M11 + old.M31,
                            M32: y * old.M22 + old.M32,
                        });
                        let hex = |c: u32| [c >> 16 & 255, c >> 8 & 255, c & 255].map(|c| c as f32 / 255.);
                        let flat = |c: u32| brush(hex(c), 1.);
                        let blend = |from: (f32, f32, u32), to: (f32, f32, u32)| {
                            let stops = [(0., from.2), (1., to.2)].map(|(position, c)| D2D1_GRADIENT_STOP { position, color: col(hex(c), 1.) });
                            let p =
                                D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: from.0, Y: from.1 }, endPoint: Vector2 { X: to.0, Y: to.1 } };
                            rt.CreateLinearGradientBrush(&p, None, &rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?)
                        };
                        rt.FillGeometry(&self.outline(lock::BOW)?, &blend((35.37, 10.71, 0x4788ff), (52.77, 31.55, 0x365dec))?, None);
                        rt.FillGeometry(&self.outline(lock::STAR)?, &flat(0x776bff)?, None);
                        rt.FillGeometry(&self.outline(lock::CROSS)?, &flat(0x00e0a7)?, None);
                        rt.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: 110.16, Y: 71.6 }, radiusX: 2.22, radiusY: 2.22 }, &flat(0xff87ff)?);
                        rt.FillRoundedRectangle(&round(17.43, 33.33, 85.13, 56.67, 3.23), &blend((48.13, 55.69, 0xffd01a), (106.86, 85.26, 0xffa600))?);
                        rt.FillRoundedRectangle(&round(17.43, 33.33, 66.95, 56.67, 3.23), &flat(0xffd01a)?);
                        let lines = flat(0xffa600)?;
                        for (at, long, high) in [
                            (17.43, 85.14, 81.75),
                            (17.43, 66.95, 41.58),
                            (84.38, 18.19, 75.05),
                            (84.38, 18.19, 68.36),
                            (84.38, 18.19, 61.66),
                            (84.38, 18.19, 54.97),
                            (84.38, 18.19, 48.28),
                            (84.38, 18.19, 41.58),
                        ] {
                            rt.DrawLine(Vector2 { X: at, Y: high }, Vector2 { X: at + long, Y: high }, &lines, 2.262054, None);
                        }
                        let ends = self.d2.CreateStrokeStyle(
                            &D2D1_STROKE_STYLE_PROPERTIES {
                                startCap: D2D1_CAP_STYLE_ROUND,
                                endCap: D2D1_CAP_STYLE_ROUND,
                                miterLimit: 10.,
                                ..Default::default()
                            },
                            None,
                        )?;
                        rt.DrawGeometry(&self.outline(lock::SHINE)?, &flat(0x9ecdff)?, 4.095565, &ends);
                        rt.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: 50.91, Y: 55.98 }, radiusX: 5.96, radiusY: 5.96 }, &flat(0x270813)?);
                        rt.FillGeometry(&self.outline(lock::HOLE)?, &flat(0x270813)?, None);
                        rt.SetTransform(&old);
                    }
                    Shape::Plate => rt.FillRoundedRectangle(&round(x, y, i.w, i.h, i.h / 2.), &brush(if light { [0.89; 3] } else { [0.07; 3] }, 1.)?),
                    Shape::Initial | Shape::Tag => {
                        rt.FillRoundedRectangle(&round(x, y, i.w, i.h, i.h / 2.), &brush(ink, 0.12)?);
                        if let Some(t) = &i.layout {
                            let (tw, th) = size(t);
                            put(t, x + (i.w - tw) / 2., y + (i.h - th) / 2., &brush(ink, 0.7)?)
                        }
                    }
                    Shape::Tint(c) => {
                        if let Some(t) = &i.layout {
                            put(t, x, y, &brush(c, 1.)?)
                        }
                    }
                    Shape::Code => rt.FillRoundedRectangle(&round(x, y, i.w, i.h, 6.), &brush([0.; 3], if light { 0.05 } else { 0.22 })?),
                    Shape::Image(n, r) => {
                        if let Some(b) = self.bitmap(rt, n) {
                            let s = b.GetSize();
                            // Filled like CSS `cover`, so avatars stay round.
                            let k = (i.w / s.width).max(i.h / s.height);
                            let brush = rt.CreateBitmapBrush(
                                &b,
                                Some(&D2D1_BITMAP_BRUSH_PROPERTIES {
                                    extendModeX: D2D1_EXTEND_MODE_CLAMP,
                                    extendModeY: D2D1_EXTEND_MODE_CLAMP,
                                    interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                }),
                                None,
                            )?;
                            brush.SetTransform(&Matrix3x2 {
                                M11: k,
                                M12: 0.,
                                M21: 0.,
                                M22: k,
                                M31: x + (i.w - s.width * k) / 2.,
                                M32: y + (i.h - s.height * k) / 2.,
                            });
                            rt.FillRoundedRectangle(&round(x, y, i.w, i.h, r), &brush);
                        } else {
                            rt.FillRoundedRectangle(&round(x, y, i.w, i.h, r), &brush(ink, 0.1)?)
                        }
                    }
                    Shape::Entry(now) => {
                        if now || on {
                            rt.FillRoundedRectangle(&round(x, y, i.w, i.h, 4.), &brush(ink, if now { 0.12 } else { 0.07 })?)
                        }
                    }
                    Shape::Field(k) if i.h > 44. => {
                        let r = round(x + 0.5, y + 0.5, i.w - 1., i.h - 1., 8.);
                        rt.FillRoundedRectangle(&r, &brush([0.; 3], if light { 0.03 } else { 0.16 })?);
                        let edit = edit.filter(|e| e.key == k);
                        rt.DrawRoundedRectangle(&r, &if edit.is_some() && k != Key::Message { brush(link, 1.)? } else { brush(ink, 0.13)? }, 1., None);
                        if let Some(e) = edit {
                            let (t, _) = self.lines(e, i.w - 24.)?;
                            let (tx, ty) = (x + 12., y + 10. - e.shift);
                            rt.PushAxisAlignedClip(&rect(x + 10., y + 10., i.w - 20., i.h - 20.), D2D1_ANTIALIAS_MODE_ALIASED);
                            let (a, b) = e.span();
                            if a != b {
                                for m in ranges(&t, a, b) {
                                    rt.FillRectangle(&rect(tx + m.left, ty + m.top, m.width.max(4.), m.height), &brush(blurple, 0.6)?)
                                }
                            }
                            put(&t, tx, ty, &brush(ink, 1.)?);
                            let (cx, cy, ch) = caret(&t, e.at);
                            rt.FillRectangle(&rect(tx + cx, ty + cy + 1., 1.2, ch - 2.), &brush(ink, 1.)?);
                            rt.PopAxisAlignedClip();
                        } else if let Some(t) = &i.layout {
                            rt.PushAxisAlignedClip(&rect(x + 10., y + 10., i.w - 20., i.h - 20.), D2D1_ANTIALIAS_MODE_ALIASED);
                            put(t, x + 12., y + 10., &brush(ink, if i.dim { 0.5 } else { 1. })?);
                            rt.PopAxisAlignedClip();
                        }
                    }
                    Shape::Select | Shape::Field(_) => {
                        let edit = edit.filter(|e| i.shape == Shape::Field(e.key));
                        let r = round(x + 0.5, y + 0.5, i.w - 1., i.h - 1., 8.);
                        rt.FillRoundedRectangle(&r, &brush([0.; 3], if light { 0.03 } else { 0.16 })?);
                        rt.DrawRoundedRectangle(&r, &if edit.is_some() { brush(link, 1.)? } else { brush(ink, if on { 0.22 } else { 0.13 })? }, 1., None);
                        if let Some(e) = edit {
                            let (t, _, th) = self.text(&e.displayed(), 16., 400, 1e5, 1)?;
                            let at = |n: usize| {
                                let (mut px, mut py, mut m) = (0., 0., DWRITE_HIT_TEST_METRICS::default());
                                let _ = t.HitTestTextPosition(n as u32, false, &mut px, &mut py, &mut m);
                                px
                            };
                            let (tx, ty) = (x + 12. - e.shift, y + (i.h - th) / 2.);
                            rt.PushAxisAlignedClip(&rect(x + 10., y, i.w - 20., i.h), D2D1_ANTIALIAS_MODE_ALIASED);
                            let (a, b) = e.span();
                            if a != b {
                                rt.FillRectangle(&rect(tx + at(a), ty, at(b) - at(a), th), &brush(blurple, 0.6)?)
                            }
                            put(&t, tx, ty, &brush(ink, 1.)?);
                            rt.FillRectangle(&rect(tx + at(e.at), ty + 1., 1.2, th - 2.), &brush(ink, 1.)?);
                            rt.PopAxisAlignedClip();
                        } else if let Some(t) = &i.layout {
                            put(t, x + 12., y + (i.h - size(t).1) / 2., &brush(ink, if i.dim { 0.5 } else { 1. })?)
                        }
                    }
                }
            }
            if let Some((y, h)) = l.thumb() {
                rt.FillRoundedRectangle(&round(l.x + l.w - 12., y, 8., h, 4.), &brush(ink, 0.25)?)
            }
            rt.PopAxisAlignedClip();
            Ok(())
        }
    }
}

/// Where character n of a text is: left, top, and how high its line is.
pub fn caret(t: &IDWriteTextLayout, n: usize) -> (f32, f32, f32) {
    let (mut x, mut y, mut m) = (0., 0., DWRITE_HIT_TEST_METRICS::default());
    unsafe {
        let _ = t.HitTestTextPosition(n as u32, false, &mut x, &mut y, &mut m);
    }
    (x, m.top, m.height)
}
/// The character at a point.
pub fn nearest(t: &IDWriteTextLayout, x: f32, y: f32) -> usize {
    let (mut trail, mut inside, mut m) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
    unsafe {
        let _ = t.HitTestPoint(x, y, &mut trail, &mut inside, &mut m);
    }
    m.textPosition as usize + if trail.as_bool() { m.length as usize } else { 0 }
}
/// What a selection covers, line by line.
pub fn ranges(t: &IDWriteTextLayout, a: usize, b: usize) -> Vec<DWRITE_HIT_TEST_METRICS> {
    unsafe {
        let mut n = 0;
        let _ = t.HitTestTextRange(a as u32, (b - a) as u32, 0., 0., None, &mut n);
        let mut v = vec![DWRITE_HIT_TEST_METRICS::default(); n as usize];
        if t.HitTestTextRange(a as u32, (b - a) as u32, 0., 0., Some(&mut v), &mut n).is_err() {
            v.clear()
        }
        v
    }
}
