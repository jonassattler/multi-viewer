//! IBM's Carbon Design System, as far as this app needs it: the colour tokens of its White
//! and Gray 100 themes, IBM Plex for text (Sans) and numbers (Mono), Carbon's icons, and the
//! controls egui does not draw the Carbon way by itself -- buttons, checkboxes, radio buttons,
//! tags, the header of the UI shell, inline notifications -- painted here.
//!
//! [`install`] sets the fonts and the egui style of both themes, once; what is drawn asks
//! [`of`] for the tokens of the theme it is drawn in. The colours are Carbon's tokens as
//! `@carbon/themes` 11.87 has them; the icons are the 32 px artboards of `@carbon/icons`
//! 11.93, rasterised for the pixels they are shown at (see `assets/README.md`).
//!
//! The plots are set in Plex too, and their series take the colours of Carbon's palette for
//! charts ([`CATEGORICAL`]) unless another is picked. Their grid and their crosshair keep
//! plotcore's colours (see `pane.rs`).

use std::collections::HashMap;
use std::f32::consts::PI;
use std::sync::{Arc, Mutex};

use egui::epaint::Vertex;
use egui::style::{ScrollStyle, WidgetVisuals};
use egui::{
    vec2, Color32, ColorImage, Context, CornerRadius, FontData, FontDefinitions, FontFamily,
    FontId, Id, Margin, Mesh, Painter, Pos2, Rect, Response, RichText, Role, Sense, Shadow, Shape,
    Stroke, StrokeKind, Style, TextStyle, TextWrapMode, TextureHandle, TextureId, TextureOptions,
    Theme, Ui, Vec2, Visuals, Widget, WidgetInfo, WidgetText,
};

use crate::colourmap::Swatch;
use crate::i18n;
use crate::names::Name;
use crate::tr;

// --- colour --------------------------------------------------------------------------------

/// One of Carbon's tag colours: its ground, its text, and its ground under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tag {
    pub background: Color32,
    pub text: Color32,
    pub hover: Color32,
    /// For an icon or a line of that colour on the ground of the app: its shade 60 on a light one,
    /// and 40 on a dark one.
    pub icon: Color32,
}

/// What Python is written in ([`crate::code`]). The roles are those of Carbon's `syntax-*` tokens, and
/// their colours are of the same palette, but not the same: of Carbon's some cannot be read on a
/// field, a text has the colour of what is around it, and a number that of a comment. Here each role
/// has a colour of its own, in its shade 70 on a light ground and 30 on a dark one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Syntax {
    pub control_keyword: Color32,
    pub keyword: Color32,
    pub function: Color32,
    pub type_name: Color32,
    pub string: Color32,
    pub escape: Color32,
    pub number: Color32,
    pub comment: Color32,
    pub operator: Color32,
}

/// A Carbon theme's colour tokens, by Carbon's names for them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tokens {
    pub dark: bool,
    pub background: Color32,
    pub background_hover: Color32,
    pub background_active: Color32,
    pub background_inverse: Color32,
    pub layer_01: Color32,
    pub layer_hover_01: Color32,
    pub layer_active_01: Color32,
    pub layer_selected_01: Color32,
    pub layer_selected_hover_01: Color32,
    /// What is selected among tags: the inverse of the ground.
    pub layer_selected_inverse: Color32,
    pub layer_accent_01: Color32,
    pub layer_accent_hover_01: Color32,
    /// What floats over a chart.
    pub layer_02: Color32,
    pub field_01: Color32,
    pub field_hover_01: Color32,
    /// A field on `layer-01` -- in a modal, on a tile -- rather than on the background.
    pub field_02: Color32,
    pub field_hover_02: Color32,
    pub border_subtle_00: Color32,
    pub border_subtle_01: Color32,
    pub border_strong_01: Color32,
    pub border_interactive: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_helper: Color32,
    pub text_placeholder: Color32,
    pub text_on_color: Color32,
    pub text_on_color_disabled: Color32,
    pub text_disabled: Color32,
    pub text_error: Color32,
    pub text_inverse: Color32,
    /// Not a Carbon token: warning text, which Carbon has none for. IBM's Yellow 60 on
    /// white, where its Yellow 30 cannot be read; Yellow 30 on Gray 100.
    pub text_warning: Color32,
    /// Not Carbon tokens: the icons of the four categories of scripts, and the names of what they
    /// make. Time series are IBM's Blue 70 on white and Blue 30 on Gray 100, analyses the
    /// magentas and highlights the teals of the same grades: the first of each on either that can
    /// still be read on a row that is selected.
    pub post_series: Color32,
    pub post_analysis: Color32,
    pub post_highlight: Color32,
    /// Key figures are Purple 80 and Purple 40, a grade darker than the others: Purple 70 and
    /// Purple 30 cannot be told from the blues without red or green. Red would be an error's.
    pub post_kpi: Color32,
    /// …on a row that is selected and under the pointer.
    pub post_kpi_selected: Color32,
    pub link_primary: Color32,
    pub link_primary_hover: Color32,
    pub icon_primary: Color32,
    pub icon_secondary: Color32,
    pub icon_disabled: Color32,
    pub icon_inverse: Color32,
    pub interactive: Color32,
    pub focus: Color32,
    pub focus_inset: Color32,
    pub highlight: Color32,
    pub button_primary: Color32,
    pub button_primary_hover: Color32,
    pub button_primary_active: Color32,
    pub button_secondary: Color32,
    pub button_secondary_hover: Color32,
    pub button_secondary_active: Color32,
    pub button_danger: Color32,
    pub button_danger_hover: Color32,
    pub button_danger_active: Color32,
    pub button_disabled: Color32,
    pub support_error: Color32,
    pub support_success: Color32,
    pub support_warning: Color32,
    pub support_info: Color32,
    pub notification_error: Color32,
    pub notification_warning: Color32,
    pub notification_info: Color32,
    pub notification_success: Color32,
    pub tag_gray: Tag,
    pub tag_green: Tag,
    pub tag_blue: Tag,
    pub tag_cyan: Tag,
    pub tag_purple: Tag,
    pub tag_teal: Tag,
    pub tag_magenta: Tag,
    pub shadow: Color32,
    pub overlay: Color32,
    /// The track of a toggle that is off.
    pub toggle_off: Color32,
    /// The outline and the letters of the AI label.
    pub border_inverse: Color32,
    /// Carbon for AI: the light that comes from the bottom of what an AI made, or from the left in
    /// a row, and what is around that.
    pub ai_aura_start: Color32,
    pub ai_aura_start_sm: Color32,
    pub ai_border_start: Color32,
    pub ai_border_end: Color32,
    pub ai_border_strong: Color32,
    /// The same of a row under the pointer, and the ground it is on then.
    pub ai_aura_hover_start: Color32,
    pub ai_aura_hover_background: Color32,
    /// The glow inside at its foot, and the shadow under it.
    pub ai_inner_shadow: Color32,
    pub ai_drop_shadow: Color32,
    pub ai_popover_background: Color32,
    pub ai_popover_shadow_outer_01: Color32,
    pub ai_popover_shadow_outer_02: Color32,
    /// What is there while an AI makes something, and the light that goes over it.
    pub ai_skeleton_background: Color32,
    pub ai_skeleton_element_background: Color32,
    /// The ground of a chat, of what is written in it, and the line around a card in it.
    pub chat_shell_background: Color32,
    pub chat_prompt_background: Color32,
    pub chat_bubble_border: Color32,
    /// What a person said in a chat, and what is around it.
    pub chat_bubble_user: Color32,
    pub chat_bubble_user_text: Color32,
    /// What can be said with a click.
    pub chat_button: Color32,
    pub chat_button_hover: Color32,
    pub chat_button_text_hover: Color32,
    pub chat_button_active: Color32,
    pub syntax: Syntax,
}

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// `rgb` at `alpha` of 255, premultiplied as egui wants it: Carbon's `rgba(…)` tokens.
const fn alpha(rgb: u32, alpha: u8) -> Color32 {
    const fn times(c: u32, a: u8) -> u8 {
        (((c & 0xff) * a as u32 + 127) / 255) as u8
    }
    Color32::from_rgba_premultiplied(
        times(rgb >> 16, alpha),
        times(rgb >> 8, alpha),
        times(rgb, alpha),
        alpha,
    )
}

const fn tag(background: u32, text: u32, hover: u32, icon: u32) -> Tag {
    Tag { background: hex(background), text: hex(text), hover: hex(hover), icon: hex(icon) }
}

/// Carbon's White theme: the light one, on a white ground.
pub const WHITE: Tokens = Tokens {
    dark: false,
    background: hex(0xffffff),
    background_hover: alpha(0x8d8d8d, 31),
    background_active: alpha(0x8d8d8d, 128),
    background_inverse: hex(0x393939),
    layer_01: hex(0xf4f4f4),
    layer_hover_01: hex(0xe8e8e8),
    layer_active_01: hex(0xc6c6c6),
    layer_selected_01: hex(0xe0e0e0),
    layer_selected_hover_01: hex(0xd1d1d1),
    layer_selected_inverse: hex(0x161616),
    layer_accent_01: hex(0xe0e0e0),
    layer_accent_hover_01: hex(0xd1d1d1),
    layer_02: hex(0xffffff),
    field_01: hex(0xf4f4f4),
    field_hover_01: hex(0xe8e8e8),
    field_02: hex(0xffffff),
    field_hover_02: hex(0xe8e8e8),
    border_subtle_00: hex(0xe0e0e0),
    border_subtle_01: hex(0xc6c6c6),
    border_strong_01: hex(0x8d8d8d),
    border_interactive: hex(0x0f62fe),
    text_primary: hex(0x161616),
    text_secondary: hex(0x525252),
    text_helper: hex(0x6f6f6f),
    text_placeholder: alpha(0x161616, 102),
    text_on_color: hex(0xffffff),
    text_on_color_disabled: hex(0x8d8d8d),
    text_disabled: alpha(0x161616, 64),
    text_error: hex(0xda1e28),
    text_inverse: hex(0xffffff),
    text_warning: hex(0x8e6a00),
    post_series: hex(0x0043ce),
    post_analysis: hex(0x9f1853),
    post_highlight: hex(0x005d5d),
    post_kpi: hex(0x491d8b),
    post_kpi_selected: hex(0x491d8b),
    link_primary: hex(0x0f62fe),
    link_primary_hover: hex(0x0043ce),
    icon_primary: hex(0x161616),
    icon_secondary: hex(0x525252),
    icon_disabled: alpha(0x161616, 64),
    icon_inverse: hex(0xffffff),
    interactive: hex(0x0f62fe),
    focus: hex(0x0f62fe),
    focus_inset: hex(0xffffff),
    highlight: hex(0xd0e2ff),
    button_primary: hex(0x0f62fe),
    button_primary_hover: hex(0x0050e6),
    button_primary_active: hex(0x002d9c),
    button_secondary: hex(0x393939),
    button_secondary_hover: hex(0x474747),
    button_secondary_active: hex(0x6f6f6f),
    button_danger: hex(0xda1e28),
    button_danger_hover: hex(0xb81921),
    button_danger_active: hex(0x750e13),
    button_disabled: hex(0xc6c6c6),
    support_error: hex(0xda1e28),
    support_success: hex(0x24a148),
    support_warning: hex(0xf1c21b),
    support_info: hex(0x0043ce),
    notification_error: hex(0xfff1f1),
    notification_warning: hex(0xfcf4d6),
    notification_info: hex(0xedf5ff),
    notification_success: hex(0xdefbe6),
    tag_gray: tag(0xe0e0e0, 0x161616, 0xd1d1d1, 0x6f6f6f),
    tag_green: tag(0xa7f0ba, 0x0e6027, 0x74e792, 0x198038),
    tag_blue: tag(0xd0e2ff, 0x0043ce, 0xb8d3ff, 0x0f62fe),
    tag_cyan: tag(0xbae6ff, 0x00539a, 0x99daff, 0x0072c3),
    tag_purple: tag(0xe8daff, 0x6929c4, 0xdcc7ff, 0x8a3ffc),
    tag_teal: tag(0x9ef0f0, 0x005d5d, 0x57e5e5, 0x007d79),
    tag_magenta: tag(0xffd6e8, 0x9f1853, 0xffbdda, 0xd02670),
    shadow: alpha(0x000000, 77),
    overlay: alpha(0x000000, 153),
    toggle_off: hex(0x8d8d8d),
    border_inverse: hex(0x161616),
    ai_aura_start: alpha(0x4589ff, 26),
    ai_aura_start_sm: alpha(0x4589ff, 41),
    ai_border_start: alpha(0xa6c8ff, 163),
    ai_border_end: hex(0x78a9ff),
    ai_border_strong: hex(0x4589ff),
    ai_aura_hover_start: alpha(0x4589ff, 82),
    ai_aura_hover_background: hex(0xedf5ff),
    ai_inner_shadow: alpha(0x4589ff, 26),
    ai_drop_shadow: alpha(0x0f62fe, 26),
    ai_popover_background: hex(0xffffff),
    ai_popover_shadow_outer_01: alpha(0x0043ce, 15),
    ai_popover_shadow_outer_02: alpha(0x000000, 10),
    ai_skeleton_background: hex(0xd0e2ff),
    ai_skeleton_element_background: hex(0x4589ff),
    chat_shell_background: hex(0xffffff),
    chat_prompt_background: hex(0xffffff),
    chat_bubble_border: hex(0xe0e0e0),
    chat_bubble_user: hex(0xe0e0e0),
    chat_bubble_user_text: hex(0x161616),
    chat_button: hex(0x0f62fe),
    chat_button_hover: alpha(0x8d8d8d, 31),
    chat_button_text_hover: hex(0x0043ce),
    chat_button_active: alpha(0x8d8d8d, 128),
    syntax: Syntax {
        control_keyword: hex(0x6929c4),
        keyword: hex(0x0043ce),
        function: hex(0x684e00),
        type_name: hex(0x005d5d),
        string: hex(0x9f1853),
        escape: hex(0x8a3800),
        number: hex(0x00539a),
        comment: hex(0x0e6027),
        operator: hex(0x343a3f),
    },
};

/// Carbon's Gray 100 theme: the dark one, on a near black.
pub const G100: Tokens = Tokens {
    dark: true,
    background: hex(0x161616),
    background_hover: alpha(0x8d8d8d, 41),
    background_active: alpha(0x8d8d8d, 102),
    background_inverse: hex(0xf4f4f4),
    layer_01: hex(0x262626),
    layer_hover_01: hex(0x333333),
    layer_active_01: hex(0x525252),
    layer_selected_01: hex(0x393939),
    layer_selected_hover_01: hex(0x474747),
    layer_selected_inverse: hex(0xf4f4f4),
    layer_accent_01: hex(0x393939),
    layer_accent_hover_01: hex(0x474747),
    layer_02: hex(0x393939),
    field_01: hex(0x262626),
    field_hover_01: hex(0x333333),
    field_02: hex(0x393939),
    field_hover_02: hex(0x474747),
    border_subtle_00: hex(0x393939),
    border_subtle_01: hex(0x525252),
    border_strong_01: hex(0x6f6f6f),
    border_interactive: hex(0x4589ff),
    text_primary: hex(0xf4f4f4),
    text_secondary: hex(0xc6c6c6),
    text_helper: hex(0xa8a8a8),
    text_placeholder: alpha(0xf4f4f4, 102),
    text_on_color: hex(0xffffff),
    text_on_color_disabled: alpha(0xffffff, 64),
    text_disabled: alpha(0xf4f4f4, 64),
    text_error: hex(0xff8389),
    text_inverse: hex(0x161616),
    text_warning: hex(0xf1c21b),
    post_series: hex(0xa6c8ff),
    post_analysis: hex(0xffafd2),
    post_highlight: hex(0x3ddbd9),
    post_kpi: hex(0xbe95ff),
    post_kpi_selected: hex(0xd4bbff),
    link_primary: hex(0x78a9ff),
    link_primary_hover: hex(0xa6c8ff),
    icon_primary: hex(0xf4f4f4),
    icon_secondary: hex(0xc6c6c6),
    icon_disabled: alpha(0xf4f4f4, 64),
    icon_inverse: hex(0x161616),
    interactive: hex(0x4589ff),
    focus: hex(0xffffff),
    focus_inset: hex(0x161616),
    highlight: hex(0x001d6c),
    button_primary: hex(0x0f62fe),
    button_primary_hover: hex(0x0050e6),
    button_primary_active: hex(0x002d9c),
    button_secondary: hex(0x6f6f6f),
    button_secondary_hover: hex(0x5e5e5e),
    button_secondary_active: hex(0x393939),
    button_danger: hex(0xda1e28),
    button_danger_hover: hex(0xb81921),
    button_danger_active: hex(0x750e13),
    button_disabled: alpha(0x8d8d8d, 77),
    support_error: hex(0xfa4d56),
    support_success: hex(0x42be65),
    support_warning: hex(0xf1c21b),
    support_info: hex(0x4589ff),
    notification_error: hex(0x262626),
    notification_warning: hex(0x262626),
    notification_info: hex(0x262626),
    notification_success: hex(0x262626),
    tag_gray: tag(0x525252, 0xf4f4f4, 0x636363, 0xa8a8a8),
    tag_green: tag(0x0e6027, 0xa7f0ba, 0x11742f, 0x42be65),
    tag_blue: tag(0x0043ce, 0xd0e2ff, 0x0053ff, 0x78a9ff),
    tag_cyan: tag(0x00539a, 0xbae6ff, 0x0066bd, 0x33b1ff),
    tag_purple: tag(0x6929c4, 0xe8daff, 0x7c3dd6, 0xbe95ff),
    tag_teal: tag(0x005d5d, 0x9ef0f0, 0x007070, 0x08bdba),
    tag_magenta: tag(0x9f1853, 0xffd6e8, 0xbf1d63, 0xff7eb6),
    shadow: alpha(0x000000, 204),
    overlay: alpha(0x000000, 153),
    toggle_off: hex(0x6f6f6f),
    border_inverse: hex(0xf4f4f4),
    ai_aura_start: alpha(0x4589ff, 26),
    ai_aura_start_sm: alpha(0x4589ff, 41),
    ai_border_start: alpha(0xa6c8ff, 92),
    ai_border_end: hex(0x4589ff),
    ai_border_strong: hex(0x78a9ff),
    ai_aura_hover_start: alpha(0x4589ff, 102),
    ai_aura_hover_background: hex(0x333333),
    ai_inner_shadow: alpha(0x4589ff, 41),
    ai_drop_shadow: alpha(0x000000, 71),
    ai_popover_background: hex(0x161616),
    ai_popover_shadow_outer_01: alpha(0x000000, 31),
    ai_popover_shadow_outer_02: alpha(0x000000, 20),
    ai_skeleton_background: alpha(0x78a9ff, 128),
    ai_skeleton_element_background: alpha(0x78a9ff, 77),
    chat_shell_background: hex(0x262626),
    chat_prompt_background: hex(0x161616),
    chat_bubble_border: hex(0x525252),
    chat_bubble_user: hex(0x393939),
    chat_bubble_user_text: hex(0xf4f4f4),
    chat_button: hex(0x78a9ff),
    chat_button_hover: alpha(0x8d8d8d, 41),
    chat_button_text_hover: hex(0xa6c8ff),
    chat_button_active: alpha(0x8d8d8d, 102),
    syntax: Syntax {
        control_keyword: hex(0xd4bbff),
        keyword: hex(0xa6c8ff),
        function: hex(0xf1c21b),
        type_name: hex(0x3ddbd9),
        string: hex(0xffafd2),
        escape: hex(0xffb784),
        number: hex(0x82cfff),
        comment: hex(0x6fdc8c),
        operator: hex(0xe0e0e0),
    },
};

/// The header of Carbon's UI shell, Gray 100 in either theme, as Carbon draws it.
pub mod header {
    use super::hex;
    use egui::Color32;

    /// Carbon's small: the header is the window's title bar as well, and leaves the room to
    /// the plots.
    pub const HEIGHT: f32 = 32.0;
    pub const BACKGROUND: Color32 = hex(0x161616);
    /// Gray 100's `background-hover` over its ground.
    pub const HOVER: Color32 = hex(0x292929);
    /// Its `layer-01`: an item whose menu is open.
    pub const OPEN: Color32 = hex(0x262626);
    pub const ACTIVE: Color32 = hex(0x393939);
    /// The line between the product's name and what follows: `border-subtle-01`.
    pub const RULE_STRONG: Color32 = hex(0x525252);
    pub const TEXT: Color32 = hex(0xc6c6c6);
    pub const TEXT_HOVER: Color32 = hex(0xf4f4f4);
    pub const FOCUS: Color32 = hex(0xffffff);
    pub const ACCENT: Color32 = hex(0x4589ff);
    /// The icons of the tabs: Blue 50, Green 40, Magenta 40 and Purple 40.
    pub const TIME_SERIES: Color32 = ACCENT;
    pub const GEOSPATIAL: Color32 = hex(0x42be65);
    pub const ANALYSIS: Color32 = hex(0xff7eb6);
    pub const KPI: Color32 = hex(0xbe95ff);
    /// The close button's ground under the pointer, and pressed: `button-danger`.
    pub const DANGER: Color32 = hex(0xda1e28);
    pub const DANGER_ACTIVE: Color32 = hex(0x750e13);
}

/// The colours of plotted series: Carbon's categorical palette for charts, its 14 colours in
/// the order Carbon gives them, as `@carbon/charts` 1.27 has them for a light ground and for a
/// dark one.
pub const CATEGORICAL: [[Color32; 14]; 2] = [
    [
        hex(0x6929c4),
        hex(0x1192e8),
        hex(0x005d5d),
        hex(0x9f1853),
        hex(0xfa4d56),
        hex(0x520408),
        hex(0x198038),
        hex(0x002d9c),
        hex(0xee5396),
        hex(0xb28600),
        hex(0x009d9a),
        hex(0x012749),
        hex(0x8a3800),
        hex(0xa56eff),
    ],
    [
        hex(0x8a3ffc),
        hex(0x33b1ff),
        hex(0x007d79),
        hex(0xff7eb6),
        hex(0xfa4d56),
        hex(0xfff1f1),
        hex(0x6fdc8c),
        hex(0x4589ff),
        hex(0xd02670),
        hex(0xd2a106),
        hex(0x08bdba),
        hex(0xbae6ff),
        hex(0xba4e00),
        hex(0xd4bbff),
    ],
];

/// The colours of paths on the map, for a light ground and a dark one, out of the same families:
/// each on its ground is told from the one before it and the one after it by those who do not see
/// red or green too.
pub const PATHS: [[Color32; 5]; 2] = [
    [hex(0x24a148), hex(0x8a3ffc), hex(0xeb6200), hex(0x0072c3), hex(0xd02670)],
    [hex(0x24a148), hex(0xa56eff), hex(0xeb6200), hex(0x1192e8), hex(0xee5396)],
];

/// What Carbon calls them.
pub const PATH_NAMES: [[&str; 5]; 2] = [
    ["Green 50", "Purple 60", "Orange 50", "Cyan 60", "Magenta 60"],
    ["Green 50", "Purple 50", "Orange 50", "Cyan 50", "Magenta 50"],
];

/// What a highlight is drawn in on a ground: its lines, and its label's ground and what is written
/// on that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub ink: Color32,
    pub tag: Color32,
    pub tag_ink: Color32,
}

impl Mark {
    /// In a colour of the user's own, which stays as it is; its label has something of it.
    pub fn custom(ink: Color32, dark: bool) -> Mark {
        let t = tokens(dark);
        let much = if dark { 0.35 } else { 0.25 };
        Mark { ink, tag: t.background.lerp_to_gamma(ink, much), tag_ink: t.text_primary }
    }
}

const fn mark(ink: u32, tag: u32, tag_ink: u32) -> Mark {
    Mark { ink: hex(ink), tag: hex(tag), tag_ink: hex(tag_ink) }
}

/// How many colours there are for highlights.
pub const MARKS: usize = 20;

/// The colours of highlights, for a light ground and a dark one. Those of the plots will not do:
/// some of them are hardly seen as a thin line or as the breath of colour a region has, others are
/// as strong as text, and a highlight could have the very colour of the line it is on. These are two
/// tones each of ten of Carbon's families, the same ones on either ground, and no two of them are
/// alike on either. Each is told from the one before it and the one after it by those who do not see
/// red or green too. They are given in this order: the first are the ones that are seen the best,
/// and red, which is an error's elsewhere, comes after them. The labels are Carbon's tags, those of
/// the second tone lighter or darker as it is.
pub const HIGHLIGHTS: [[Mark; MARKS]; 2] = [
    [
        mark(0x005d5d, 0x9ef0f0, 0x004144),
        mark(0x198038, 0xa7f0ba, 0x044317),
        mark(0x8a3ffc, 0xe8daff, 0x491d8b),
        mark(0xd02670, 0xffd6e8, 0x740937),
        mark(0x684e00, 0xfddc69, 0x483700),
        mark(0x0072c3, 0xbae6ff, 0x003a6d),
        mark(0xba4e00, 0xffd9be, 0x5e2900),
        mark(0x4589ff, 0xd0e2ff, 0x002d9c),
        mark(0xa2191f, 0xffd7d9, 0x750e13),
        mark(0x8d8d8d, 0xe0e0e0, 0x393939),
        mark(0x0f62fe, 0xa6c8ff, 0x001d6c),
        mark(0xee5396, 0xfff0f7, 0x9f1853),
        mark(0x004144, 0x3ddbd9, 0x022b30),
        mark(0xeb6200, 0xfff2e8, 0x8a3800),
        mark(0x6f6f6f, 0xc6c6c6, 0x262626),
        mark(0x483700, 0xf1c21b, 0x302400),
        mark(0x24a148, 0xdefbe6, 0x0e6027),
        mark(0x6929c4, 0xd4bbff, 0x31135e),
        mark(0x750e13, 0xffb3b8, 0x520408),
        mark(0x00539a, 0x82cfff, 0x012749),
    ],
    [
        mark(0x3ddbd9, 0x005d5d, 0x9ef0f0),
        mark(0x42be65, 0x0e6027, 0xa7f0ba),
        mark(0xbe95ff, 0x6929c4, 0xe8daff),
        mark(0xffafd2, 0x9f1853, 0xffd6e8),
        mark(0xf1c21b, 0x684e00, 0xfddc69),
        mark(0x33b1ff, 0x00539a, 0xbae6ff),
        mark(0xff832b, 0x8a3800, 0xffd9be),
        mark(0xa6c8ff, 0x0043ce, 0xd0e2ff),
        mark(0xfa4d56, 0xa2191f, 0xffd7d9),
        mark(0xa8a8a8, 0x525252, 0xe0e0e0),
        mark(0x0f62fe, 0x002d9c, 0xa6c8ff),
        mark(0xffd6e8, 0xd02670, 0xfff0f7),
        mark(0x009d9a, 0x004144, 0x3ddbd9),
        mark(0xffb784, 0xba4e00, 0xfff2e8),
        mark(0x6f6f6f, 0x393939, 0xc6c6c6),
        mark(0xb28600, 0x483700, 0xf1c21b),
        mark(0xa7f0ba, 0x198038, 0xdefbe6),
        mark(0x8a3ffc, 0x491d8b, 0xd4bbff),
        mark(0xda1e28, 0x750e13, 0xffb3b8),
        mark(0x0072c3, 0x003a6d, 0x82cfff),
    ],
];

/// What they are called, on either ground: what is dark or light of its family on the one is so on
/// the other. Scripts name them like that, so these are not to change.
pub const HIGHLIGHT_NAMES: [&str; MARKS] = [
    "Teal",
    "Green",
    "Purple",
    "Magenta",
    "Yellow",
    "Cyan",
    "Orange",
    "Blue",
    "Red",
    "Gray",
    "Dark Blue",
    "Light Magenta",
    "Dark Teal",
    "Light Orange",
    "Dark Gray",
    "Dark Yellow",
    "Light Green",
    "Dark Purple",
    "Dark Red",
    "Dark Cyan",
];

/// The places of the two tones of each family, that which has the family's name alone first.
pub fn highlight_families() -> Vec<[usize; 2]> {
    let names = HIGHLIGHT_NAMES.iter().enumerate();
    let of = |(i, name): (usize, &&str)| {
        let other = HIGHLIGHT_NAMES.iter().position(|n| n.split(' ').nth(1) == Some(*name))?;
        Some([i, other])
    };
    names.filter_map(of).collect()
}

/// One of these names as the user reads it.
pub fn highlight_name(name: &str) -> &str {
    match name {
        "Blue" => tr!("options-ink-blue"),
        "Dark Blue" => tr!("options-ink-dark-blue"),
        "Cyan" => tr!("options-ink-cyan"),
        "Dark Cyan" => tr!("options-ink-dark-cyan"),
        "Gray" => tr!("options-ink-gray"),
        "Dark Gray" => tr!("options-ink-dark-gray"),
        "Green" => tr!("options-ink-green"),
        "Light Green" => tr!("options-ink-light-green"),
        "Magenta" => tr!("options-ink-magenta"),
        "Light Magenta" => tr!("options-ink-light-magenta"),
        "Orange" => tr!("options-ink-orange"),
        "Light Orange" => tr!("options-ink-light-orange"),
        "Purple" => tr!("options-ink-purple"),
        "Dark Purple" => tr!("options-ink-dark-purple"),
        "Red" => tr!("options-ink-red"),
        "Dark Red" => tr!("options-ink-dark-red"),
        "Teal" => tr!("options-ink-teal"),
        "Dark Teal" => tr!("options-ink-dark-teal"),
        "Yellow" => tr!("options-ink-yellow"),
        "Dark Yellow" => tr!("options-ink-dark-yellow"),
        other => other,
    }
}

/// How much lighter one colour is than the other, as WCAG has it.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let light = |c: Color32| {
        let [r, g, b, _] = egui::Rgba::from(c).to_array();
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

/// How far apart two colours are for the eye, from 0 to 100: their distance in Oklab.
pub fn apart(a: Color32, b: Color32) -> f32 {
    let lab = |c: Color32| {
        let [r, g, b, _] = egui::Rgba::from(c).to_array();
        let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        [
            0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
            1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
            0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
        ]
    };
    let (a, b) = (lab(a), lab(b));
    100.0 * a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f32>().sqrt()
}

/// What Carbon calls the colours of the plots.
pub const CATEGORICAL_NAMES: [[&str; 14]; 2] = [
    [
        "Purple 70",
        "Cyan 50",
        "Teal 70",
        "Magenta 70",
        "Red 50",
        "Red 90",
        "Green 60",
        "Blue 80",
        "Magenta 50",
        "Yellow 50",
        "Teal 50",
        "Cyan 90",
        "Orange 70",
        "Purple 50",
    ],
    [
        "Purple 60",
        "Cyan 40",
        "Teal 60",
        "Magenta 40",
        "Red 50",
        "Red 10",
        "Green 30",
        "Blue 50",
        "Magenta 60",
        "Yellow 40",
        "Teal 40",
        "Cyan 20",
        "Orange 60",
        "Purple 30",
    ],
];

/// One of the names above as the user reads it: the family in their language, and the grade.
pub fn colour_name(name: &str) -> String {
    let Some((family, grade)) = name.rsplit_once(' ') else { return name.to_owned() };
    let family = match family {
        "Red" => tr!("options-ink-red"),
        "Magenta" => tr!("options-ink-magenta"),
        "Purple" => tr!("options-ink-purple"),
        "Blue" => tr!("options-ink-blue"),
        "Cyan" => tr!("options-ink-cyan"),
        "Teal" => tr!("options-ink-teal"),
        "Green" => tr!("options-ink-green"),
        "Yellow" => tr!("options-ink-yellow"),
        "Orange" => tr!("options-ink-orange"),
        other => other,
    };
    format!("{family} {grade}")
}

/// The tokens of a theme.
pub fn tokens(dark: bool) -> &'static Tokens {
    if dark {
        &G100
    } else {
        &WHITE
    }
}

/// The tokens of the theme `ui` is drawn in.
pub fn of(ui: &Ui) -> &'static Tokens {
    tokens(ui.visuals().dark_mode)
}

// --- type ----------------------------------------------------------------------------------

/// `body-compact-01`: what most text is set in.
pub const BODY: f32 = 14.0;
/// `label-01` and `helper-text-01`: labels of fields, counts, helper text.
pub const LABEL: f32 = 12.0;
/// `heading-03`: what a modal is called.
pub const HEADING: f32 = 20.0;
/// Numbers, in Plex Mono: between `code-01` and `code-02`, to sit beside 14 px text.
pub const CODE: f32 = 13.0;

const SANS: &str = "IBM Plex Sans";
const SEMIBOLD: &str = "IBM Plex Sans SemiBold";
const ITALIC: &str = "IBM Plex Sans Italic";
const SEMIBOLD_ITALIC: &str = "IBM Plex Sans SemiBold Italic";
const CONDENSED: &str = "IBM Plex Sans Condensed";
const CONDENSED_ITALIC: &str = "IBM Plex Sans Condensed Italic";
const MONO: &str = "IBM Plex Mono";

/// IBM Plex Sans: a family of its own, and not egui's proportional one, which keeps egui's
/// fonts.
pub fn sans(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SANS.into()))
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

/// What Carbon Charts sets all in a chart in that is no title: its numbers, names and tooltip.
pub fn condensed(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(CONDENSED.into()))
}

/// The italics of `font`, if that is [`sans`], [`semibold`] or [`condensed`]: of another it is
/// itself.
pub fn italic(font: &FontId) -> FontId {
    let family = match &font.family {
        FontFamily::Name(name) if **name == *SANS => ITALIC,
        FontFamily::Name(name) if **name == *SEMIBOLD => SEMIBOLD_ITALIC,
        FontFamily::Name(name) if **name == *CONDENSED => CONDENSED_ITALIC,
        _ => return font.clone(),
    };
    FontId::new(font.size, FontFamily::Name(family.into()))
}

/// IBM Plex Mono: a family of its own, as [`sans`] is.
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(MONO.into()))
}

/// A number, or something mostly made of them, as a label: in Plex Mono.
pub fn num(text: impl Into<String>) -> RichText {
    RichText::new(text).font(mono(CODE))
}

/// The key of a key and its value: `label-01` in the secondary text colour.
pub fn key(ui: &Ui, text: impl Into<String>) -> RichText {
    RichText::new(text).font(sans(LABEL)).color(of(ui).text_secondary)
}

/// IBM Plex, as families of its own, with egui's fonts behind it for the few characters it
/// has not.
pub fn fonts() -> FontDefinitions {
    let mut f = FontDefinitions::default();
    let faces: [(&str, &'static [u8]); 7] = [
        (SANS, include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf")),
        (SEMIBOLD, include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf")),
        (ITALIC, include_bytes!("../assets/fonts/IBMPlexSans-Italic.ttf")),
        (SEMIBOLD_ITALIC, include_bytes!("../assets/fonts/IBMPlexSans-SemiBoldItalic.ttf")),
        (CONDENSED, include_bytes!("../assets/fonts/IBMPlexSansCondensed-Regular.ttf")),
        (CONDENSED_ITALIC, include_bytes!("../assets/fonts/IBMPlexSansCondensed-Italic.ttf")),
        (MONO, include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf")),
    ];
    for (name, bytes) in faces {
        f.font_data.insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    }
    let behind = |family: FontFamily| f.families.get(&family).cloned().unwrap_or_default();
    let (proportional, monospace) =
        (behind(FontFamily::Proportional), behind(FontFamily::Monospace));
    let with = |first: &[&str], rest: &[String]| -> Vec<String> {
        first.iter().map(|s| (*s).to_owned()).chain(rest.iter().cloned()).collect()
    };
    f.families.insert(FontFamily::Name(SANS.into()), with(&[SANS], &proportional));
    f.families.insert(FontFamily::Name(SEMIBOLD.into()), with(&[SEMIBOLD, SANS], &proportional));
    f.families.insert(FontFamily::Name(ITALIC.into()), with(&[ITALIC, SANS], &proportional));
    let both = with(&[SEMIBOLD_ITALIC, SEMIBOLD, SANS], &proportional);
    f.families.insert(FontFamily::Name(SEMIBOLD_ITALIC.into()), both);
    f.families.insert(FontFamily::Name(CONDENSED.into()), with(&[CONDENSED, SANS], &proportional));
    let both = with(&[CONDENSED_ITALIC, CONDENSED, SANS], &proportional);
    f.families.insert(FontFamily::Name(CONDENSED_ITALIC.into()), both);
    f.families.insert(FontFamily::Name(MONO.into()), with(&[MONO], &monospace));
    f
}

/// The bytes of the fonts of a family, the first first.
pub fn faces(family: &FontFamily) -> Vec<Arc<dyn AsRef<[u8]> + Send + Sync>> {
    let f = fonts();
    let names = f.families.get(family).into_iter().flatten();
    names.filter_map(|name| f.font_data.get(name)).map(|data| data.font.clone()).collect()
}

// --- egui's style --------------------------------------------------------------------------

/// egui's style in a Carbon theme: Plex, Carbon's sizes, square corners, fills rather than
/// outlines, and the theme's colours.
pub fn style(style: &mut Style, t: &Tokens) {
    use TextStyle::{Body, Button, Heading, Monospace, Small};
    style.text_styles = [
        (Small, sans(LABEL)),
        (Body, sans(BODY)),
        (Button, sans(BODY)),
        (Heading, sans(HEADING)),
        (Monospace, mono(CODE)),
    ]
    .into();
    style.drag_value_text_style = Monospace;

    let s = &mut style.spacing;
    s.item_spacing = vec2(8.0, 4.0);
    s.button_padding = vec2(12.0, 3.0);
    s.interact_size = vec2(40.0, 24.0);
    s.indent = 16.0;
    s.icon_width = 16.0;
    s.icon_width_inner = 8.0;
    s.icon_spacing = 8.0;
    // A popover's; a menu has its own (see `menu_style`).
    s.menu_margin = Margin::symmetric(16, 12);
    s.window_margin = Margin::same(16);
    s.tooltip_width = 288.0;
    s.combo_height = 320.0;
    // Beside what scrolls rather than over it: a bar over the list covered the buttons at
    // its right.
    s.scroll = ScrollStyle {
        bar_width: 8.0,
        handle_min_length: 24.0,
        bar_inner_margin: 4.0,
        bar_outer_margin: 0.0,
        ..ScrollStyle::solid()
    };

    let v = &mut style.visuals;
    *v = if t.dark { Visuals::dark() } else { Visuals::light() };
    let flat = |fill: Color32, ink: Color32| WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: Stroke::NONE,
        corner_radius: CornerRadius::ZERO,
        fg_stroke: Stroke::new(1.0, ink),
        expansion: 0.0,
    };
    v.widgets.noninteractive = WidgetVisuals {
        // A separator, a panel's edge.
        bg_stroke: Stroke::new(1.0, t.border_subtle_00),
        ..flat(t.background, t.text_primary)
    };
    v.widgets.inactive = flat(t.field_01, t.text_primary);
    v.widgets.hovered = flat(t.field_hover_01, t.text_primary);
    v.widgets.active = flat(t.layer_active_01, t.text_primary);
    v.widgets.open = flat(t.field_hover_01, t.text_primary);
    // What egui takes these for is the handle of a scroll bar; a widget's own fill is the weak
    // one. In the fill of a field the handle could not be told from its track until the pointer
    // was on it, and where the wheel had scrolled to was not to be seen.
    v.widgets.inactive.bg_fill = t.border_strong_01;
    (v.widgets.hovered.bg_fill, v.widgets.active.bg_fill) = (t.icon_secondary, t.icon_secondary);
    // Selected text; and the outline of a focused text box, which is Carbon's focus.
    v.selection.bg_fill = t.highlight;
    v.selection.stroke = Stroke::new(2.0, t.focus);
    v.weak_text_color = Some(t.text_secondary);
    v.hyperlink_color = t.link_primary;
    v.faint_bg_color = t.layer_01;
    v.extreme_bg_color = t.field_01;
    v.text_edit_bg_color = Some(t.field_01);
    v.code.bg_color = t.layer_01;
    v.warn_fg_color = t.text_warning;
    v.error_fg_color = t.text_error;
    let shadow = Shadow { offset: [0, 2], blur: 6, spread: 0, color: t.shadow };
    v.window_corner_radius = CornerRadius::ZERO;
    v.window_shadow = shadow;
    v.window_fill = t.layer_01;
    v.window_stroke = Stroke::NONE;
    v.menu_corner_radius = CornerRadius::ZERO;
    v.panel_fill = t.background;
    v.popup_shadow = shadow;
    v.button_frame = true;
    v.collapsing_header_frame = false;
    v.indent_has_left_vline = false;
    (v.grid.striped, v.table.striped) = (false, false);
    v.text_cursor.stroke.color = t.text_primary;
}

/// Set IBM Plex and the Carbon style of both themes, once a context.
pub fn install(ctx: &Context) {
    let id = Id::unique("carbon installed");
    if ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(id, true));
    ctx.set_fonts(fonts());
    ctx.style_mut_of(Theme::Light, |s| style(s, &WHITE));
    ctx.style_mut_of(Theme::Dark, |s| style(s, &G100));
}

// --- icons ---------------------------------------------------------------------------------

/// The Carbon icons the app shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    /// A line that goes up and down: channels.
    Activity,
    Add,
    /// "AI" in a box with a spark at its corner: the chat with it.
    AiGenerate,
    /// "AI" and an arrow: what opens the chat with it.
    AiLaunch,
    /// "AI" in a box, as the AI label is: what an AI wrote.
    AiLabel,
    ArrowUp,
    ArrowsHorizontal,
    /// What is to be known.
    Book,
    CaretDown,
    CaretRight,
    /// Bars side by side over two axes: what an analysis makes.
    ChartHistogram,
    /// A line over two axes.
    ChartLine,
    Checkmark,
    CheckmarkFilled,
    ChevronDown,
    ChevronRight,
    Close,
    /// Every group closed.
    CollapseAll,
    /// Angle brackets: a program.
    Code,
    Copy,
    /// A sheet of paper: files.
    Document,
    Draggable,
    /// A pencil over a line: what gives something another name.
    Edit,
    Email,
    ErrorFilled,
    /// Every group open.
    ExpandAll,
    /// An arrow up out of a tray.
    Export,
    FitToScreen,
    /// What marks a place: highlights.
    Flag,
    Folder,
    FolderOpen,
    /// A function of x: post processing.
    FunctionMath,
    /// Two equal rows, one above the other: as much room for every plot.
    HorizontalView,
    Image,
    Information,
    InformationFilled,
    /// An arrow out of a box: what takes something out to stand on its own.
    Launch,
    /// Two links of a chain: what moves together.
    Link,
    List,
    /// A pin over a map.
    Map,
    /// A line, upright, level, up and down to the right: which way lines run.
    LineVertical,
    LineHorizontal,
    LineRising,
    LineFalling,
    Maximize,
    /// A gauge: a key figure.
    Meter,
    /// The mouse's arrow. Not one of Carbon's.
    Pointer,
    RotateFit,
    /// Two windows, one over the other: a maximised window back to its size.
    Popup,
    /// A clock with an arrow around it: what was before.
    Recent,
    /// An arrow in a circle: back to what it was.
    Reset,
    RightPanelClose,
    RightPanelOpen,
    /// What something is measured with: units.
    Ruler,
    Save,
    Search,
    Send,
    SendFilled,
    Settings,
    /// Sliders: what the user puts together.
    SettingsAdjust,
    /// Carbon's empty checkbox: a window's outline, for maximising it.
    Square,
    Stop,
    Subtract,
    /// A letter of here beside one of elsewhere: languages.
    Translate,
    TrashCan,
    Undo,
    WarningAltFilled,
}

macro_rules! icon {
    ($name:literal) => {
        include_bytes!(concat!("../assets/icons/", $name, ".svg"))
    };
}

impl Icon {
    fn svg(self) -> &'static [u8] {
        match self {
            Icon::Activity => icon!("activity"),
            Icon::Add => icon!("add"),
            Icon::AiGenerate => icon!("ai-generate"),
            Icon::AiLaunch => icon!("ai-launch"),
            Icon::AiLabel => icon!("ai-label"),
            Icon::ArrowUp => icon!("arrow--up"),
            Icon::Book => icon!("book"),
            Icon::ChevronRight => icon!("chevron--right"),
            Icon::Code => icon!("code"),
            Icon::Copy => icon!("copy"),
            Icon::Folder => icon!("folder"),
            Icon::Image => icon!("image"),
            Icon::Information => icon!("information"),
            Icon::Recent => icon!("recently-viewed"),
            Icon::Ruler => icon!("ruler"),
            Icon::Save => icon!("save"),
            Icon::Send => icon!("send"),
            Icon::SendFilled => icon!("send--filled"),
            Icon::Stop => icon!("stop--filled--alt"),
            Icon::Translate => icon!("translate"),
            Icon::TrashCan => icon!("trash-can"),
            Icon::Undo => icon!("undo"),
            Icon::ChartHistogram => icon!("chart--histogram"),
            Icon::ChartLine => icon!("chart--line"),
            Icon::Flag => icon!("flag"),
            Icon::Link => icon!("link"),
            Icon::Meter => icon!("meter"),
            Icon::Map => icon!("map"),
            Icon::ArrowsHorizontal => icon!("arrows--horizontal"),
            Icon::CaretDown => icon!("caret--down"),
            Icon::CaretRight => icon!("caret--right"),
            Icon::Checkmark => icon!("checkmark"),
            Icon::CheckmarkFilled => icon!("checkmark--filled"),
            Icon::ChevronDown => icon!("chevron--down"),
            Icon::Close => icon!("close"),
            Icon::CollapseAll => icon!("collapse-all"),
            Icon::Document => icon!("document"),
            Icon::Draggable => icon!("draggable"),
            Icon::Edit => icon!("edit"),
            Icon::Email => icon!("email"),
            Icon::ErrorFilled => icon!("error--filled"),
            Icon::ExpandAll => icon!("expand-all"),
            Icon::Export => icon!("export"),
            Icon::FitToScreen => icon!("fit-to-screen"),
            Icon::FolderOpen => icon!("folder--open"),
            Icon::FunctionMath => icon!("function-math"),
            Icon::HorizontalView => icon!("horizontal-view"),
            Icon::InformationFilled => icon!("information--filled"),
            Icon::Launch => icon!("launch"),
            Icon::List => icon!("list"),
            Icon::LineVertical => icon!("line--vertical"),
            Icon::LineHorizontal => icon!("line--horizontal"),
            Icon::LineRising => icon!("line--thin"),
            Icon::LineFalling => icon!("line--falling"),
            Icon::Maximize => icon!("maximize"),
            Icon::Pointer => icon!("pointer"),
            Icon::RotateFit => icon!("rotate-fit"),
            Icon::Popup => icon!("popup"),
            Icon::Reset => icon!("reset"),
            Icon::RightPanelClose => icon!("right-panel--close"),
            Icon::RightPanelOpen => icon!("right-panel--open"),
            Icon::Search => icon!("search"),
            Icon::Settings => icon!("settings"),
            Icon::SettingsAdjust => icon!("settings--adjust"),
            Icon::Square => icon!("checkbox"),
            Icon::Subtract => icon!("subtract"),
            Icon::WarningAltFilled => icon!("warning--alt--filled"),
        }
    }

    /// What a filled icon leaves open -- the `!` of a warning -- to be painted in a colour of
    /// its own.
    fn inner(self) -> Option<&'static [u8]> {
        Some(match self {
            Icon::CheckmarkFilled => icon!("checkmark--filled--inner"),
            Icon::ErrorFilled => icon!("error--filled--inner"),
            Icon::InformationFilled => icon!("information--filled--inner"),
            Icon::WarningAltFilled => icon!("warning--alt--filled--inner"),
            _ => return None,
        })
    }
}

/// An icon's texture: the icon, whether it is its inner part, its size in pixels.
type TextureKey = (Icon, bool, u32);

/// The textures icons were rasterised into, by icon, layer and size in pixels; kept with the
/// context, whose textures they are.
#[derive(Clone, Default)]
struct Textures(Arc<Mutex<HashMap<TextureKey, TextureHandle>>>);

/// An icon as coverage in white, `px` pixels square, for a tint to colour.
fn rasterise(svg: &[u8], px: u32) -> Option<ColorImage> {
    use resvg::{tiny_skia, usvg};
    let options = usvg::Options::default();
    let tree = usvg::Tree::from_data(svg, &options, &usvg::Resolvers::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(px, px)?;
    let scale = px as f32 / tree.size().width();
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    let pixels = pixmap
        .pixels()
        .iter()
        .map(|p| {
            let a = p.alpha();
            Color32::from_rgba_premultiplied(a, a, a, a)
        })
        .collect();
    Some(ColorImage::new([px as usize, px as usize], pixels))
}

fn texture(ctx: &Context, icon: Icon, inner: bool, px: u32) -> Option<TextureId> {
    let cache = ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Textures>(Id::unique("carbon icon textures")).clone()
    });
    let mut cache = cache.0.lock().ok()?;
    if let Some(t) = cache.get(&(icon, inner, px)) {
        return Some(t.id());
    }
    let svg = if inner { icon.inner()? } else { icon.svg() };
    let image = rasterise(svg, px)?;
    let name = format!("carbon {icon:?}{} {px} px", if inner { " inner" } else { "" });
    let handle = ctx.load_texture(name, image, TextureOptions::LINEAR);
    let id = handle.id();
    cache.insert((icon, inner, px), handle);
    Some(id)
}

/// The texture of an icon for `rect`, and where that goes.
fn layer(painter: &Painter, rect: Rect, icon: Icon, inner: bool) -> Option<(TextureId, Rect)> {
    let ppp = painter.pixels_per_point();
    let px = (rect.width().min(rect.height()) * ppp).round().max(1.0) as u32;
    let texture = texture(painter.ctx(), icon, inner, px)?;
    // On whole pixels, as it was rasterised: nothing is blurred by resampling.
    let size = px as f32 / ppp;
    let min = rect.center() - Vec2::splat(size / 2.0);
    let min = Pos2::new((min.x * ppp).round() / ppp, (min.y * ppp).round() / ppp);
    Some((texture, Rect::from_min_size(min, Vec2::splat(size))))
}

fn paint_layer(painter: &Painter, rect: Rect, icon: Icon, inner: bool, tint: Color32) {
    let Some((texture, rect)) = layer(painter, rect, icon, inner) else { return };
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    painter.image(texture, rect, uv, tint);
}

/// An icon in `rect` (square, its size the icon's), in one colour.
pub fn paint_icon(painter: &Painter, rect: Rect, icon: Icon, tint: Color32) {
    paint_layer(painter, rect, icon, false, tint);
}

/// The same beside a name that is written upwards, turned as that is. By a quarter, so that its
/// pixels are still those of the screen.
pub fn paint_upright_icon(painter: &Painter, rect: Rect, icon: Icon, tint: Color32) {
    let Some((texture, r)) = layer(painter, rect, icon, false) else { return };
    let mut mesh = Mesh::with_texture(texture);
    let corners = [r.left_bottom(), r.left_top(), r.right_top(), r.right_bottom()];
    for (pos, (u, v)) in corners.into_iter().zip([(0., 0.), (1., 0.), (1., 1.), (0., 1.)]) {
        mesh.vertices.push(Vertex { pos, uv: Pos2::new(u, v), color: tint });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}

/// A filled icon in two colours: the shape, and what it leaves open (the `!` of a warning).
pub fn paint_filled(painter: &Painter, rect: Rect, icon: Icon, shape: Color32, inner: Color32) {
    paint_layer(painter, rect, icon, true, inner);
    paint_layer(painter, rect, icon, false, shape);
}

/// The warning Carbon marks something with: a yellow triangle, its `!` dark.
pub fn paint_warning(painter: &Painter, rect: Rect, t: &Tokens) {
    paint_filled(painter, rect, Icon::WarningAltFilled, t.support_warning, Color32::BLACK);
}

/// A warning icon and a label after it, which has more than one line where there is not the room: the icon
/// is beside the first.
pub fn warning_label(ui: &mut Ui, text: impl Into<WidgetText>) -> Response {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let line = ui.text_style_height(&TextStyle::Body).max(16.0);
        let (rect, _) = ui.allocate_exact_size(vec2(16.0, line), Sense::hover());
        let icon = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
        paint_warning(ui.painter(), icon, of(ui));
        ui.add(egui::Label::new(text).wrap())
    })
    .inner
}

/// A chevron, pointing down at `turn` 0 and turned clockwise by `turn` radians.
pub fn paint_chevron(painter: &Painter, centre: Pos2, turn: f32, colour: Color32) {
    let (sin, cos) = turn.sin_cos();
    let at = |x: f32, y: f32| centre + vec2(x * cos - y * sin, x * sin + y * cos);
    painter.line(vec![at(-4.5, -2.25), at(0.0, 2.25), at(4.5, -2.25)], Stroke::new(1.5, colour));
}

/// The caret of a tree view, pointing down at `turn` 0 and turned clockwise by `turn` radians: that of
/// [`Icon::CaretDown`], which cannot be turned.
pub fn paint_caret(painter: &Painter, centre: Pos2, turn: f32, colour: Color32) {
    let (sin, cos) = turn.sin_cos();
    let at = |x: f32, y: f32| centre + vec2(x * cos - y * sin, x * sin + y * cos);
    let corners = vec![at(-4.0, -2.5), at(4.0, -2.5), at(0.0, 2.5)];
    painter.add(Shape::convex_polygon(corners, colour, Stroke::NONE));
}

/// How a column of a table is sorted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sorting {
    Not,
    Up,
    Down,
}

/// How large the arrows of a table's header are.
pub const SORT_ICON: f32 = 20.0;

/// Carbon's `arrow--up`, `arrow--down` and `arrows--vertical`, in lines: a picture takes no icons.
pub fn paint_sorting(painter: &Painter, centre: Pos2, sorting: Sorting, colour: Color32) {
    let stroke = Stroke::new(2.0 * SORT_ICON / 32.0, colour);
    let arrow = |x: f32, from: f32, to: f32, wing: f32| {
        let at = |x: f32, y: f32| centre + (vec2(x, y) - Vec2::splat(16.0)) * (SORT_ICON / 32.0);
        let back = to + wing * (from - to).signum();
        painter.line_segment([at(x, from), at(x, to)], stroke);
        painter.line(vec![at(x - wing, back), at(x, to), at(x + wing, back)], stroke);
    };
    match sorting {
        Sorting::Up => arrow(16.0, 28.0, 5.4, 9.3),
        Sorting::Down => arrow(16.0, 4.0, 26.6, 9.3),
        Sorting::Not => {
            arrow(9.0, 28.0, 5.4, 5.3);
            arrow(23.0, 4.0, 26.6, 5.3);
        }
    }
}

// --- what an AI made ------------------------------------------------------------------------

/// The AI label's sizes, by its height: Carbon's mini, extra small and small.
pub const AI_MINI: f32 = 16.0;
pub const AI_XS: f32 = 24.0;
pub const AI_SM: f32 = 32.0;

/// Carbon's AI label in `rect`, a square: what an AI made is always marked by it, and nothing else
/// is. Under the pointer it is the inverse of itself.
pub fn paint_ai_label(p: &Painter, t: &Tokens, rect: Rect, hot: bool) {
    let (ground, ink) = match hot {
        true => (t.border_inverse, t.text_inverse),
        false => (Color32::TRANSPARENT, t.text_primary),
    };
    let size = match rect.height() {
        h if h < 18.0 => 9.0,
        h if h < 28.0 => 12.0,
        _ => 16.0,
    };
    let edge = Stroke::new(1.0, t.border_inverse);
    p.rect(rect, CornerRadius::ZERO, ground, edge, StrokeKind::Inside);
    p.text(rect.center(), egui::Align2::CENTER_CENTER, tr!("common-ai"), semibold(size), ink);
}

/// The AI label at `rect`, which opens a popover that says why it is there.
pub fn ai_label_at(ui: &Ui, rect: Rect, id: Id, about: impl FnOnce(&mut Ui)) -> Response {
    let response =
        ui.interact(rect.expand((24.0 - rect.height()).max(0.0) / 2.0), id, Sense::click());
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
    let t = of(ui);
    paint_ai_label(ui.painter(), t, rect, response.hovered() || open);
    if response.has_focus() {
        let ring = Stroke::new(2.0, t.focus);
        ui.painter().rect_stroke(rect, CornerRadius::ZERO, ring, StrokeKind::Inside);
    }
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, tr!("common-ai")));
    ai_popover(&response, about);
    response
}

/// The same where the next thing goes.
pub fn ai_label(ui: &mut Ui, size: f32, about: impl FnOnce(&mut Ui)) -> Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let id = ui.next_auto_id().with("ai label");
    ui.skip_ahead_auto_ids(1);
    ai_label_at(ui, rect, id, about)
}

/// How round the corners are of what floats or stands on its own in Carbon for AI: the popover of
/// the label, a card in a chat, and what is written in there.
pub const AI_ROUND: f32 = 8.0;

/// The popover of the AI label.
fn ai_popover(label: &Response, about: impl FnOnce(&mut Ui)) {
    /// How far its caret stands out, and half of how wide that is.
    const CARET: f32 = 6.0;
    let t = tokens(label.ctx.global_style().visuals.dark_mode);
    let shadow =
        Shadow { offset: [0, 12], blur: 32, spread: 0, color: t.ai_popover_shadow_outer_01 };
    let frame = egui::Frame::new()
        .fill(t.ai_popover_background)
        .corner_radius(AI_ROUND)
        .shadow(shadow)
        .inner_margin(Margin::same(24));
    egui::Popup::menu(label)
        .frame(frame)
        .gap(CARET + 2.0)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(280.0);
            let under: Vec<_> = (0..5).map(|_| ui.painter().add(Shape::Noop)).collect();
            // Not as a menu has it, which stretches its lines from edge to edge.
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), about);
            let rect = ui.min_rect().expand(24.0);
            // The caret points at the label from below it, or from over it, unless that is beside.
            let below = rect.center().y > label.rect.center().y;
            let (edge, turn, ink) = match below {
                true => (rect.top(), -1.0, t.ai_border_start),
                false => (rect.bottom(), 1.0, t.ai_border_end),
            };
            // As near to the middle of the label as the round corners let it be.
            let along = rect.x_range().shrink(AI_ROUND + CARET);
            let x = along.clamp(label.rect.center().x);
            let caret = label.rect.x_range().contains(x).then(|| {
                let at = |x: f32, out: f32| Pos2::new(x, edge + turn * out);
                [at(x - CARET, -1.0), at(x, CARET), at(x + CARET, -1.0)]
            });
            let [ground, line] = match caret {
                Some(caret) => [
                    Shape::convex_polygon(caret.to_vec(), t.ai_popover_background, Stroke::NONE),
                    Shape::line(caret.to_vec(), Stroke::new(1.0, ink)),
                ],
                None => [Shape::Noop, Shape::Noop],
            };
            let shapes = [
                aura(rect, AI_ROUND, t.ai_aura_start),
                foot_glow(rect, AI_ROUND, t.ai_inner_shadow),
                ai_edge(rect, AI_ROUND, t),
                ground,
                line,
            ];
            let outside = ui.painter().with_clip_rect(rect.expand(2.0 * CARET));
            under.into_iter().zip(shapes).for_each(|(at, shape)| outside.set(at, shape));
        });
}

/// What an AI made, or wants to do: Carbon's tile with an AI label, which is lit from below, glows
/// at its foot and has a line around it that gets stronger towards that.
pub fn ai_tile<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    let t = of(ui);
    let shadow = Shadow { offset: [0, 4], blur: 8, spread: 0, color: t.ai_drop_shadow };
    let frame = chat_frame(t).shadow(shadow);
    frame.show(ui, |ui| {
        let under: Vec<_> = (0..3).map(|_| ui.painter().add(Shape::Noop)).collect();
        ui.set_width(ui.available_width());
        let inner = add(ui);
        let rect = ui.min_rect().expand(CARD_PAD);
        let shapes = [
            aura(rect, AI_ROUND, t.ai_aura_start),
            foot_glow(rect, AI_ROUND, t.ai_inner_shadow),
            ai_edge(rect, AI_ROUND, t),
        ];
        under.into_iter().zip(shapes).for_each(|(at, shape)| ui.painter().set(at, shape));
        inner
    })
}

/// Carbon's card in a chat, of what no AI made.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    let t = of(ui);
    let shown = chat_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    });
    let line = Stroke::new(1.0, t.chat_bubble_border);
    ui.painter().rect_stroke(shown.response.rect, AI_ROUND, line, StrokeKind::Inside);
    shown
}

/// What is around the content of a card.
const CARD_PAD: f32 = 16.0;

fn chat_frame(t: &Tokens) -> egui::Frame {
    egui::Frame::new()
        .fill(t.chat_shell_background)
        .corner_radius(AI_ROUND)
        .inner_margin(Margin::same(CARD_PAD as i8))
}

/// The ground of a panel that is about what an AI made, over all of `rect`: `fill`, lit from below,
/// with a glow at the foot. The line around it is [`ai_outline`].
pub fn ai_panel(p: &Painter, t: &Tokens, rect: Rect, fill: Color32) {
    p.rect_filled(rect, CornerRadius::ZERO, fill);
    p.add(aura(rect, 0.0, t.ai_aura_start_sm));
    p.add(foot_glow(rect, 0.0, t.ai_inner_shadow));
}

/// The ground of the chat, over all of `rect`: lit from below, without the glow, as in Carbon's AI
/// Chat, where what is said covers that. The prompt line covers the foot of it.
pub fn chat_ground(p: &Painter, t: &Tokens, rect: Rect) {
    p.rect_filled(rect, CornerRadius::ZERO, t.chat_shell_background);
    p.add(aura(rect, 0.0, t.ai_aura_start_sm));
}

/// The line around a panel of an AI's, on all of its sides: pale at the top, and stronger towards
/// the foot, which is where its light is from. Drawn after what is in the panel, that reaches as far.
/// `right` is whether it has one at the right, and not that of a panel that has one of its own.
pub fn ai_outline(p: &Painter, t: &Tokens, rect: Rect, right: bool) {
    let (from, to) = (t.ai_border_start, t.ai_border_end);
    let mut lines = Mesh::default();
    // The corners are the upright ones': where two were, they would be darker.
    let across = Rect::from_x_y_ranges(rect.shrink(1.0).x_range(), rect.y_range());
    let across = if right { across } else { across.with_max_x(rect.right()) };
    let mut part = |part: Rect, [top, bottom]: [Color32; 2]| {
        let first = lines.vertices.len() as u32;
        for (y, ink) in [(part.top(), top), (part.bottom(), bottom)] {
            lines.colored_vertex(Pos2::new(part.left(), y), ink);
            lines.colored_vertex(Pos2::new(part.right(), y), ink);
        }
        lines.add_triangle(first, first + 1, first + 2);
        lines.add_triangle(first + 1, first + 3, first + 2);
    };
    part(rect.with_max_x(rect.left() + 1.0), [from, to]);
    if right {
        part(rect.with_min_x(rect.right() - 1.0), [from, to]);
    }
    part(across.with_max_y(rect.top() + 1.0), [from; 2]);
    part(across.with_min_y(rect.bottom() - 1.0), [to; 2]);
    p.add(Shape::mesh(lines));
}

/// Widgets on the ground of a chat: that is a layer in the dark theme, and none in the light one.
pub fn on_chat(ui: &mut Ui) {
    if of(ui).chat_shell_background == of(ui).layer_01 {
        on_layer(ui);
    }
}

/// The line around what an AI made: it gets stronger towards the bottom.
pub fn ai_edge(rect: Rect, round: f32, t: &Tokens) -> Shape {
    let inside = rect.shrink(0.5 + round);
    let corners =
        [inside.right_bottom(), inside.left_bottom(), inside.left_top(), inside.right_top()];
    let arc = |(quarter, centre): (usize, Pos2)| {
        (0..=6).map(move |i| {
            let turn = (quarter as f32 + i as f32 / 6.0) * PI / 2.0;
            centre + round * vec2(turn.cos(), turn.sin())
        })
    };
    let points = corners.into_iter().enumerate().flat_map(arc).collect();
    let (from, to) = (t.ai_border_start, t.ai_border_end);
    let (top, tall) = (rect.top(), rect.height().max(1.0));
    let stroke = egui::epaint::PathStroke::new_uv(1.0, move |_, at| {
        from.lerp_to_gamma(to, ((at.y - top) / tall).clamp(0.0, 1.0))
    });
    Shape::Path(egui::epaint::PathShape {
        points,
        closed: true,
        fill: Color32::TRANSPARENT,
        stroke,
    })
}

/// How strong Carbon's `ai-gradient` is at a `part` of its way: half of it is gone at 30 %, which is
/// what CSS's hint at 15 % of the whole means where the light ends at 50 %.
fn fades(part: f32) -> f32 {
    1.0 - part.clamp(0.0, 1.0).powf(0.5_f32.ln() / 0.3_f32.ln())
}

/// The light at the bottom of something an AI made: it is gone halfway up, and most of it within
/// the first 15 %.
pub fn aura(rect: Rect, round: f32, colour: Color32) -> Shape {
    let half = rect.height() / 2.0;
    from_below(rect, round, half, colour, |up| fades(up / half.max(1.0)))
}

/// The glow within the foot of what an AI made. Carbon has it as a shadow inside that begins 15 px
/// over the edge and is blurred over 70 px, `inset 0 -80px 70px -65px`.
pub fn foot_glow(rect: Rect, round: f32, colour: Color32) -> Shape {
    // Of a blur's bell curve so much is left at that height.
    let left = |up: f32| 1.0 / (1.0 + ((up - 15.0) / 35.0 * 1.7).exp());
    from_below(rect, round, rect.height().min(120.0), colour, left)
}

/// `colour` in the lowest `tall` of `rect`, as strong at each height over its bottom as it `is`.
fn from_below(
    rect: Rect,
    round: f32,
    tall: f32,
    colour: Color32,
    is: impl Fn(f32) -> f32,
) -> Shape {
    let mut mesh = Mesh::default();
    let round = round.min(tall).min(rect.width() / 2.0);
    let corner = (0..=6).map(|i| round * i as f32 / 6.0);
    let rest = (1..=16).map(|i| round + (tall - round) * i as f32 / 16.0);
    for (row, up) in corner.chain(rest).enumerate() {
        let inset = round - (round.powi(2) - (round - up).max(0.0).powi(2)).max(0.0).sqrt();
        let left = colour.gamma_multiply(is(up));
        let y = rect.bottom() - up;
        mesh.colored_vertex(Pos2::new(rect.left() + inset, y), left);
        mesh.colored_vertex(Pos2::new(rect.right() - inset, y), left);
        if row > 0 {
            let i = 2 * row as u32;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i + 1, i);
        }
    }
    Shape::mesh(mesh)
}

/// The light from the left, in a row of a table or a list.
pub fn row_aura(rect: Rect, colour: Color32) -> Shape {
    let mut mesh = Mesh::default();
    for i in 0..=8u32 {
        let part = i as f32 / 8.0;
        let x = rect.left() + rect.width() / 2.0 * part;
        let left = colour.gamma_multiply(fades(part));
        mesh.colored_vertex(Pos2::new(x, rect.top()), left);
        mesh.colored_vertex(Pos2::new(x, rect.bottom()), left);
        if i > 0 {
            let i = 2 * i;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i + 1, i);
        }
    }
    Shape::mesh(mesh)
}

/// The row of a table that an AI had a part in, over its ground, or what is like one, as the bar over
/// a plot: light from the left, as Carbon has it, and a line at its left edge.
pub fn ai_row(p: &Painter, t: &Tokens, rect: Rect, light: Color32) {
    p.add(row_aura(rect, light));
    p.vline(rect.left() + 0.5, rect.y_range(), Stroke::new(1.0, t.ai_border_strong));
}

/// Carbon's AI skeleton of a text, `width` wide: something that an AI is writing right now. A light
/// goes over its lines.
pub fn ai_skeleton(ui: &mut Ui, width: f32) {
    for part in [1.0, 0.85, 0.6] {
        let (line, _) = ui.allocate_exact_size(vec2(width, 16.0), Sense::hover());
        skeleton_line(ui, line.with_max_x(line.left() + width * part));
        ui.add_space(8.0);
    }
}

fn skeleton_line(ui: &Ui, rect: Rect) {
    /// How long the light takes from one side to the other, in seconds.
    const TURN: f64 = 1.25;
    if !ui.is_rect_visible(rect) {
        return;
    }
    ui.ctx().request_repaint();
    let t = of(ui);
    let round = AI_ROUND.min(rect.height() / 2.0);
    ui.painter().rect_filled(rect, round, t.ai_skeleton_background);
    let part = (ui.input(|i| i.time) / TURN).fract() as f32;
    let eased = egui::emath::easing::quadratic_in_out(part);
    // As wide as what it goes over, it is strongest in its middle.
    let middle = rect.left() + rect.width() * (2.0 * eased - 0.5);
    let mut mesh = Mesh::default();
    let corner = |i: i32| round * i as f32 / 8.0;
    let straight = rect.width() - 2.0 * round;
    let steps = (0..8).map(corner).chain((0..=24).map(|i| round + straight * i as f32 / 24.0));
    let steps = steps.chain((0..8).rev().map(|i| rect.width() - corner(i)));
    for (i, along) in steps.enumerate() {
        let side = along.min(rect.width() - along);
        let inset = round - (round.powi(2) - (round - side).max(0.0).powi(2)).max(0.0).sqrt();
        let x = rect.left() + along;
        let strong = 0.5 * (1.0 - (x - middle).abs() / (rect.width() / 2.0)).max(0.0);
        let ink = t.ai_skeleton_element_background.gamma_multiply(strong);
        mesh.colored_vertex(Pos2::new(x, rect.top() + inset), ink);
        mesh.colored_vertex(Pos2::new(x, rect.bottom() - inset), ink);
        if i > 0 {
            let i = 2 * i as u32;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i + 1, i);
        }
    }
    ui.painter().add(Shape::mesh(mesh));
}

/// The three dots of Carbon's chat, in the middle of `rect`: the model reads or thinks.
pub fn processing(ui: &Ui, rect: Rect) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    ui.ctx().request_repaint();
    let ink = of(ui).interactive;
    let (time, scale) = (ui.input(|i| i.time), rect.size().min_elem() / 32.0);
    for dot in 0..3 {
        // One after the other they swell, and shrink again more slowly.
        let part = (time - f64::from(dot) / 6.0).rem_euclid(1.0) as f32;
        let swollen = match part {
            p if p < 0.25 => p / 0.25,
            p => (1.0 - (p - 0.25) / 0.667).max(0.0),
        };
        let radius = egui::lerp(0.875..=2.5, swollen) + 0.86;
        let at = rect.center() + vec2((dot as f32 - 1.0) * 8.0 * scale, 0.0);
        ui.painter().circle_filled(at, radius * scale, ink);
    }
}

/// Carbon's quick action in a chat: what can be said with a click. A long one takes more lines.
pub fn chat_button(ui: &mut Ui, text: &str) -> Response {
    let t = of(ui);
    let most = (ui.available_width() - 32.0).max(16.0);
    let job =
        egui::text::LayoutJob::simple(text.to_owned(), sans(BODY), Color32::PLACEHOLDER, most);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let size = vec2(galley.size().x + 32.0, (galley.size().y + 14.0).max(32.0));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let round = 16.0;
    let enabled = ui.is_enabled();
    let (fill, line, ink) = match (enabled, response.is_pointer_button_down_on()) {
        (false, _) => (Color32::TRANSPARENT, t.button_disabled, t.text_disabled),
        (_, true) => (t.chat_button_active, Color32::TRANSPARENT, t.chat_button_text_hover),
        _ if response.hovered() => {
            (t.chat_button_hover, Color32::TRANSPARENT, t.chat_button_text_hover)
        }
        _ => (Color32::TRANSPARENT, t.chat_button, t.chat_button),
    };
    let p = painter(ui);
    p.rect(rect, round, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    if response.has_focus() {
        p.rect_stroke(rect, round, Stroke::new(2.0, t.focus), StrokeKind::Inside);
    }
    p.galley(rect.min + vec2(16.0, (size.y - galley.size().y) / 2.0), galley, ink);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, text));
    response
}

// --- controls ------------------------------------------------------------------------------

/// A painter for `ui` that paints in full colour where `ui` is disabled too: a Carbon control
/// has colours of its own for that, which egui's fading would only wash out.
fn painter(ui: &Ui) -> Painter {
    let mut p = ui.painter().clone();
    if !ui.is_enabled() {
        p.set_opacity(1.0);
    }
    p
}

/// Carbon's focus: a 2 px line inside the control, and a 1 px one inside that.
pub(crate) fn focus_ring(p: &Painter, t: &Tokens, rect: Rect, inset: bool) {
    p.rect_stroke(rect, CornerRadius::ZERO, Stroke::new(2.0, t.focus), StrokeKind::Inside);
    if inset {
        let inner = rect.shrink(2.0);
        p.rect_stroke(
            inner,
            CornerRadius::ZERO,
            Stroke::new(1.0, t.focus_inset),
            StrokeKind::Inside,
        );
    }
}

/// The kinds of Carbon button this app uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The one action a place is for: blue.
    Primary,
    /// An action beside the primary one: gray.
    Secondary,
    /// A lesser action, text only until the pointer is on it.
    Ghost,
    /// An action that removes something.
    Danger,
}

/// A Carbon button's height: extra small, small, large, extra large.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// 24 px
    Xs,
    /// 32 px
    Sm,
    /// 48 px
    Lg,
    /// 64 px, its text at the top: the foot of a modal.
    Xl,
}

/// A Carbon button: a filled rectangle, square corners, no outline, its text at the left and
/// an icon, if any, at the right.
#[must_use = "add it with ui.add(…)"]
pub struct Button {
    text: String,
    kind: Kind,
    size: Size,
    icon: Option<Icon>,
    width: Option<f32>,
}

impl Button {
    /// Its height, and what is beside its text.
    fn height_and_pad(&self) -> (f32, f32) {
        match self.size {
            Size::Xs => (24.0, 8.0),
            Size::Sm => (32.0, 16.0),
            Size::Lg => (48.0, 16.0),
            Size::Xl => (64.0, 16.0),
        }
    }

    /// As narrow as it can be: it has no text that is cut off.
    pub fn least_width(&self, ui: &Ui) -> f32 {
        let icon = if self.icon.is_some() { 16.0 + 8.0 } else { 0.0 };
        text_width(ui, &self.text) + 2.0 * self.height_and_pad().1 + icon
    }

    pub fn new(kind: Kind, text: impl Into<String>) -> Button {
        Button { text: text.into(), kind, size: Size::Sm, icon: None, width: None }
    }

    pub fn primary(text: impl Into<String>) -> Button {
        Button::new(Kind::Primary, text)
    }

    pub fn secondary(text: impl Into<String>) -> Button {
        Button::new(Kind::Secondary, text)
    }

    pub fn ghost(text: impl Into<String>) -> Button {
        Button::new(Kind::Ghost, text)
    }

    pub fn danger(text: impl Into<String>) -> Button {
        Button::new(Kind::Danger, text)
    }

    pub fn size(mut self, size: Size) -> Button {
        self.size = size;
        self
    }

    pub fn icon(mut self, icon: Icon) -> Button {
        self.icon = Some(icon);
        self
    }

    /// As wide as this, or as its text if that is wider.
    pub fn width(mut self, width: f32) -> Button {
        self.width = Some(width);
        self
    }
}

/// How wide a text is in the size of the body, which is that of buttons and fields.
pub fn text_width(ui: &Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), sans(BODY), Color32::PLACEHOLDER).size().x
}

impl Widget for Button {
    fn ui(self, ui: &mut Ui) -> Response {
        let t = of(ui);
        let (height, pad) = self.height_and_pad();
        let galley =
            ui.painter().layout_no_wrap(self.text.clone(), sans(BODY), Color32::PLACEHOLDER);
        let natural = self.least_width(ui);
        let width = self.width.map_or(natural, |w| w.max(natural));
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
        let enabled = ui.is_enabled();
        if ui.is_rect_visible(rect) {
            let down = response.is_pointer_button_down_on();
            let hot = response.hovered();
            let pick = |rest: Color32, hover: Color32, active: Color32| {
                if down {
                    active
                } else if hot {
                    hover
                } else {
                    rest
                }
            };
            let (fill, ink) = match (self.kind, enabled) {
                (Kind::Ghost, false) => (Color32::TRANSPARENT, t.text_disabled),
                (_, false) => (t.button_disabled, t.text_on_color_disabled),
                (Kind::Primary, true) => (
                    pick(t.button_primary, t.button_primary_hover, t.button_primary_active),
                    t.text_on_color,
                ),
                (Kind::Secondary, true) => (
                    pick(t.button_secondary, t.button_secondary_hover, t.button_secondary_active),
                    t.text_on_color,
                ),
                (Kind::Danger, true) => (
                    pick(t.button_danger, t.button_danger_hover, t.button_danger_active),
                    t.text_on_color,
                ),
                (Kind::Ghost, true) => (
                    pick(Color32::TRANSPARENT, t.background_hover, t.background_active),
                    if hot { t.link_primary_hover } else { t.link_primary },
                ),
            };
            let p = painter(ui);
            p.rect_filled(rect, CornerRadius::ZERO, fill);
            // The largest has its line where that of one of 48 px is.
            let line = match self.size {
                Size::Xl => rect.top() + 24.0,
                _ => rect.center().y,
            };
            let at = Pos2::new(rect.left() + pad, line - galley.size().y / 2.0);
            p.galley(at, galley, ink);
            if let Some(icon) = self.icon {
                let centre = Pos2::new(rect.right() - pad - 8.0, line);
                paint_icon(&p, Rect::from_center_size(centre, Vec2::splat(16.0)), icon, ink);
            }
            if response.has_focus() {
                focus_ring(&p, t, rect, self.kind != Kind::Ghost);
            }
        }
        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &self.text));
        response
    }
}

/// An icon-only ghost button, `size` square, its icon 16 px.
pub fn icon_button(ui: &mut Ui, icon: Icon, size: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    paint_icon_button(ui, rect, &response, icon);
    response
}

/// An icon-only ghost button at `rect`.
pub fn icon_button_at(ui: &mut Ui, rect: Rect, id: Id, icon: Icon) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    paint_icon_button(ui, rect, &response, icon);
    response
}

/// A ghost button that is a row of a list, `rect`: its icon in the middle of the part `at` of that, and
/// its text after it.
pub fn row_button_at(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    (icon, at): (Icon, Rect),
    text: &str,
) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    let enabled = ui.is_enabled();
    if ui.is_rect_visible(rect) {
        let t = of(ui);
        let p = ui.painter();
        let (fill, ink) = match (enabled, response.is_pointer_button_down_on(), response.hovered())
        {
            (false, ..) => (Color32::TRANSPARENT, t.text_disabled),
            (_, true, _) => (t.background_active, t.link_primary_hover),
            (_, _, true) => (t.background_hover, t.link_primary_hover),
            _ => (Color32::TRANSPARENT, t.link_primary),
        };
        p.rect_filled(rect, CornerRadius::ZERO, fill);
        paint_icon(p, Rect::from_center_size(at.center(), Vec2::splat(16.0)), icon, ink);
        let galley = p.layout_no_wrap(text.to_owned(), sans(BODY), ink);
        p.galley(Pos2::new(at.right(), rect.center().y - galley.size().y / 2.0), galley, ink);
        if response.has_focus() {
            focus_ring(p, t, rect, false);
        }
    }
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, text));
    response
}

/// What a row of a list is dragged by, at `rect`.
pub fn grip_at(ui: &mut Ui, rect: Rect, id: Id) -> Response {
    let response = ui.interact(rect, id, Sense::drag());
    paint_icon_button(ui, rect, &response, Icon::Draggable);
    response.on_hover_cursor(egui::CursorIcon::Grab)
}

/// An icon-only button at `rect` that is on or off, for what is known by a colour: on it is filled
/// as its `tag` is, and off it is a ghost button with its icon in that colour.
pub fn hued_button_at(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    (icon, tag): (Icon, Tag),
    on: bool,
    name: &str,
) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    let enabled = ui.is_enabled();
    if ui.is_rect_visible(rect) {
        let t = of(ui);
        let (fill, ink) = match (enabled, on, response.hovered()) {
            (false, ..) => (Color32::TRANSPARENT, t.icon_disabled),
            (_, true, false) => (tag.background, tag.text),
            (_, true, true) => (tag.hover, tag.text),
            (_, false, true) => (t.background_hover, tag.icon),
            (_, false, false) => (Color32::TRANSPARENT, tag.icon),
        };
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::ZERO, fill);
        paint_icon(p, Rect::from_center_size(rect.center(), Vec2::splat(16.0)), icon, ink);
        if response.has_focus() {
            focus_ring(p, t, rect, false);
        }
    }
    response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, on, name));
    response
}

/// The inset of a tool's icon and its name, and what is between them.
const TOOL_PAD: f32 = 12.0;
const TOOL_GAP: f32 = 8.0;

/// How wide a tool with a name is.
pub fn tool_width(ui: &Ui, name: &str) -> f32 {
    let galley = ui.painter().layout_no_wrap(name.to_owned(), sans(BODY), Color32::WHITE);
    (2.0 * TOOL_PAD + 16.0 + TOOL_GAP + galley.size().x).ceil()
}

/// How tall the first line of every panel is. They start at the same height, so that the lines
/// under them are one line across the window.
pub const HEAD_H: f32 = 32.0;

/// The line under the first line of a panel, `head`.
pub fn head_line(ui: &Ui, head: Rect) {
    let stroke = Stroke::new(1.0, of(ui).border_subtle_00);
    ui.painter().hline(head.x_range(), head.bottom() - 0.5, stroke);
}

/// A button of a toolbar, at `rect`: ghost, its icon before its name, if it has the room for
/// one.
pub fn tool_button(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    icon: Icon,
    name: Option<&str>,
    enabled: bool,
) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, id, sense);
    if ui.is_rect_visible(rect) {
        let t = of(ui);
        let p = ui.painter();
        let hot = enabled && response.hovered();
        let fill = match (enabled && response.is_pointer_button_down_on(), hot) {
            (true, _) => t.background_active,
            (_, true) => t.background_hover,
            (_, false) => Color32::TRANSPARENT,
        };
        p.rect_filled(rect, CornerRadius::ZERO, fill);
        let (ink, text) = match enabled {
            false => (t.icon_disabled, t.text_disabled),
            true => (t.icon_primary, t.text_primary),
        };
        let x = if name.is_some() { rect.left() + TOOL_PAD + 8.0 } else { rect.center().x };
        let centre = Pos2::new(x, rect.center().y);
        paint_icon(p, Rect::from_center_size(centre, Vec2::splat(16.0)), icon, ink);
        if let Some(name) = name {
            let galley = p.layout_no_wrap(name.to_owned(), sans(BODY), text);
            let at = Pos2::new(x + 8.0 + TOOL_GAP, rect.center().y - galley.size().y / 2.0);
            p.galley(at, galley, text);
        }
        if response.has_focus() {
            focus_ring(p, t, rect, false);
        }
    }
    let label = name.unwrap_or_default();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    response
}

/// An icon-only button at `rect` that removes something: Carbon's danger, ghost -- red at
/// rest, and white on red under the pointer, so that what a click does is said before it.
pub fn danger_icon_button_at(ui: &mut Ui, rect: Rect, id: Id, icon: Icon) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    if ui.is_rect_visible(rect) {
        let t = of(ui);
        let p = ui.painter();
        let (ground, ink) = if !ui.is_enabled() {
            (Color32::TRANSPARENT, t.icon_disabled)
        } else if response.is_pointer_button_down_on() {
            (t.button_danger_active, t.text_on_color)
        } else if response.hovered() {
            (t.button_danger_hover, t.text_on_color)
        } else {
            (Color32::TRANSPARENT, t.support_error)
        };
        p.rect_filled(rect, CornerRadius::ZERO, ground);
        paint_icon(p, Rect::from_center_size(rect.center(), Vec2::splat(16.0)), icon, ink);
        if response.has_focus() {
            focus_ring(p, t, rect, false);
        }
    }
    response
}

/// `galley`, a line of Plex Sans `size` px, at `left` and centred on `centre` by its letters.
/// A line's own middle is above the middle of what is written in it -- the room over the
/// capitals is larger than the room under the baseline -- which shows in anything as low as
/// a tag.
pub fn paint_centred(
    p: &Painter,
    left: f32,
    centre: f32,
    galley: Arc<egui::Galley>,
    size: f32,
    ink: Color32,
) {
    let ppp = p.pixels_per_point();
    let y = centre - galley.size().y / 2.0 - 0.06 * size;
    p.galley(Pos2::new(left, (y * ppp).round() / ppp), galley, ink);
}

/// One letter in the middle of `rect`, by what of it is inked: a font's line is centred by
/// its height and its advance, and a letter sits in neither's middle.
pub fn paint_letter(p: &Painter, rect: Rect, letter: &str, font: FontId, ink: Color32) {
    let galley = p.layout_no_wrap(letter.to_owned(), font, ink);
    let at = rect.center() - galley.mesh_bounds.center().to_vec2();
    let ppp = p.pixels_per_point();
    // Upright strokes on whole pixels stay sharp.
    p.galley(Pos2::new((at.x * ppp).round() / ppp, (at.y * ppp).round() / ppp), galley, ink);
}

/// The look of an icon-only ghost button at `rect`, for a response had elsewhere.
pub fn paint_icon_button(ui: &Ui, rect: Rect, response: &Response, icon: Icon) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let t = of(ui);
    let p = ui.painter();
    if response.is_pointer_button_down_on() {
        p.rect_filled(rect, CornerRadius::ZERO, t.background_active);
    } else if response.hovered() {
        p.rect_filled(rect, CornerRadius::ZERO, t.background_hover);
    }
    let ink = if ui.is_enabled() { t.icon_primary } else { t.icon_disabled };
    paint_icon(p, Rect::from_center_size(rect.center(), Vec2::splat(16.0)), icon, ink);
    if response.has_focus() {
        focus_ring(p, t, rect, false);
    }
}

/// A Carbon checkbox drawn at `rect` (16 px): a box outlined in the primary icon colour, or
/// filled with it and ticked in the inverse.
pub fn paint_checkbox(p: &Painter, t: &Tokens, rect: Rect, checked: bool, enabled: bool) {
    let ink = if enabled { t.icon_primary } else { t.icon_disabled };
    let corner = CornerRadius::same(2);
    if checked {
        p.rect_filled(rect, corner, ink);
        let (c, s) = (rect.center(), rect.width() / 16.0);
        let tick = vec![c + vec2(-4.0, 0.2) * s, c + vec2(-1.4, 2.8) * s, c + vec2(4.0, -2.8) * s];
        p.line(tick, Stroke::new(1.6 * s, t.icon_inverse));
    } else {
        p.rect_stroke(rect, corner, Stroke::new(1.0, ink), StrokeKind::Inside);
    }
}

/// A Carbon radio button drawn at `rect` (20 px): a ring, and a dot in it when it is the one.
pub fn paint_radio(p: &Painter, t: &Tokens, rect: Rect, checked: bool, enabled: bool) {
    let ink = if enabled { t.icon_primary } else { t.icon_disabled };
    let c = rect.center();
    p.circle_stroke(c, rect.width() / 2.0 - 0.5, Stroke::new(1.0, ink));
    if checked {
        p.circle_filled(c, rect.width() / 5.0, ink);
    }
}

/// How large a checkbox and a radio button are.
const CHECKBOX: f32 = 16.0;
const RADIO: f32 = 20.0;

/// A box or a ring, `side` large, with its label: what a checkbox and a radio button share.
/// `corner` is that of the focus around it.
fn choice(
    ui: &mut Ui,
    text: WidgetText,
    checked: bool,
    (side, corner): (f32, u8),
    paint: fn(&Painter, &Tokens, Rect, bool, bool),
) -> Response {
    let t = of(ui);
    let gap = 8.0;
    let wrap = (ui.available_width() - side - gap).max(40.0);
    let galley = text.into_galley(ui, Some(TextWrapMode::Wrap), wrap, TextStyle::Body);
    let height = galley.size().y.max(ui.spacing().interact_size.y);
    let size = vec2(side + gap + galley.size().x, height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let enabled = ui.is_enabled();
        let p = painter(ui);
        let first_line = galley.rows.first().map_or(height, |r| r.rect().height());
        let text_top = rect.center().y - galley.size().y / 2.0;
        let mark = Rect::from_center_size(
            Pos2::new(rect.left() + side / 2.0, text_top + first_line / 2.0),
            Vec2::splat(side),
        );
        paint(&p, t, mark, checked, enabled);
        if response.has_focus() {
            p.rect_stroke(
                mark.expand(3.0),
                CornerRadius::same(corner),
                Stroke::new(2.0, t.focus),
                StrokeKind::Inside,
            );
        }
        let ink = if enabled { t.text_primary } else { t.text_disabled };
        p.galley(Pos2::new(mark.right() + gap, text_top), galley.clone(), ink);
    }
    response
}

/// A Carbon checkbox: `ui.add(Checkbox::new(&mut value, "text"))`, or `ui.add_enabled`.
#[must_use = "add it with ui.add(…)"]
pub struct Checkbox<'a> {
    value: &'a mut bool,
    text: WidgetText,
}

impl<'a> Checkbox<'a> {
    pub fn new(value: &'a mut bool, text: impl Into<WidgetText>) -> Checkbox<'a> {
        Checkbox { value, text: text.into() }
    }
}

impl Widget for Checkbox<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let label = self.text.text().to_owned();
        let mut response = choice(ui, self.text, *self.value, (CHECKBOX, 3), paint_checkbox);
        if response.clicked() {
            *self.value = !*self.value;
            response.mark_changed();
        }
        let (enabled, value) = (ui.is_enabled(), *self.value);
        response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, value, &label));
        response
    }
}

/// How wide a checkbox with a label of one line is.
pub fn checkbox_width(ui: &Ui, text: &str) -> f32 {
    let font = TextStyle::Body.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, Color32::WHITE);
    (CHECKBOX + 8.0 + galley.size().x).ceil()
}

/// A Carbon checkbox for `value`.
pub fn checkbox(ui: &mut Ui, value: &mut bool, text: impl Into<WidgetText>) -> Response {
    ui.add(Checkbox::new(value, text))
}

/// Carbon's small toggle, 32 × 16 px, and what it is of after it: it switches something on or off,
/// where a checkbox picks something.
pub fn toggle(ui: &mut Ui, value: &mut bool, text: &str) -> Response {
    toggle_that_says(ui, value, text, text)
}

/// The same as a field of a form: its name is over it, and beside it stands what holds now.
pub fn toggle_field(ui: &mut Ui, value: &mut bool, name: &str, off_on: [&str; 2]) -> Response {
    ui.label(key(ui, name));
    let says = off_on[usize::from(*value)];
    toggle_that_says(ui, value, name, says)
}

fn toggle_that_says(ui: &mut Ui, value: &mut bool, name: &str, text: &str) -> Response {
    const TRACK: Vec2 = vec2(32.0, 16.0);
    let t = of(ui);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), sans(BODY), t.text_primary);
    let size = vec2(TRACK.x + 8.0 + galley.size().x, TRACK.y.max(galley.size().y).max(24.0));
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let (enabled, on) = (ui.is_enabled(), *value);
    response.widget_info(|| WidgetInfo::selected(Role::Switch, enabled, on, name));
    let p = painter(ui);
    let track =
        Rect::from_center_size(Pos2::new(rect.left() + TRACK.x / 2.0, rect.center().y), TRACK);
    let fill = match (enabled, on) {
        (false, _) => t.button_disabled,
        (_, true) => t.support_success,
        (_, false) => t.toggle_off,
    };
    p.rect_filled(track, CornerRadius::same(8), fill);
    let x = if on { track.right() - 8.0 } else { track.left() + 8.0 };
    let knob = if enabled { t.text_on_color } else { t.text_on_color_disabled };
    p.circle_filled(Pos2::new(x, track.center().y), 5.0, knob);
    if on {
        // Carbon's own check mark for it, which is no icon: 6 × 5 px in the knob.
        let from = Pos2::new(x - 3.0, track.center().y - 2.5);
        let line = [vec2(0.5, 2.1), vec2(2.2, 3.85), vec2(5.5, 0.5)].map(|by| from + by);
        p.add(Shape::line(line.to_vec(), Stroke::new(1.4, fill)));
    }
    let ink = if enabled { t.text_primary } else { t.text_disabled };
    paint_centred(&p, track.right() + 8.0, rect.center().y, galley, 0.0, ink);
    if response.has_focus() {
        let ring = Stroke::new(2.0, t.focus);
        p.rect_stroke(track.expand(3.0), CornerRadius::same(11), ring, StrokeKind::Inside);
    }
    response
}

/// A Carbon slider over `range`, `width` wide: a thin track, filled up to a round handle. It is
/// dragged, clicked, or moved by the arrow keys.
pub fn slider(
    ui: &mut Ui,
    value: &mut u8,
    range: std::ops::RangeInclusive<u8>,
    width: f32,
    name: &str,
) -> Response {
    const HANDLE: f32 = 7.0;
    const HELD: f32 = 10.0;
    const TRACK: f32 = 4.0;
    let (rect, mut response) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click_and_drag());
    let (least, most) = (f32::from(*range.start()), f32::from(*range.end()));
    let track = rect.x_range().shrink(HANDLE);
    let before = *value;
    if let Some(at) = response.interact_pointer_pos() {
        let share = ((at.x - track.min) / track.span()).clamp(0.0, 1.0);
        *value = (least + share * (most - least)).round() as u8;
    }
    if response.has_focus() {
        // Or the arrows would take the focus to what is beside it.
        let keys = egui::EventFilter { horizontal_arrows: true, ..Default::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, keys));
        let pressed = |key| ui.input(|i| i.num_presses(key)).min(255) as u8;
        let more = value.saturating_add(pressed(egui::Key::ArrowRight));
        *value = more.saturating_sub(pressed(egui::Key::ArrowLeft));
    }
    *value = (*value).clamp(*range.start(), *range.end());
    if *value != before {
        response.mark_changed();
    }
    let enabled = ui.is_enabled();
    if ui.is_rect_visible(rect) {
        let t = of(ui);
        let p = painter(ui);
        let (hot, held) = (enabled && response.hovered(), enabled && response.dragged());
        let ink = match (enabled, held) {
            (false, _) => t.icon_disabled,
            (true, true) => t.interactive,
            (true, false) => t.icon_primary,
        };
        let filled = if response.has_focus() { t.interactive } else { ink };
        let share = (f32::from(*value) - least) / (most - least);
        let at = Pos2::new(track.min + share * track.span(), rect.center().y);
        p.hline(track, at.y, Stroke::new(TRACK, t.border_subtle_01));
        p.hline(track.min..=at.x, at.y, Stroke::new(TRACK, filled));
        let handle = if hot || held { HELD } else { HANDLE };
        p.circle_filled(at, handle, ink);
        if response.has_focus() {
            p.circle_stroke(at, handle + 2.0, Stroke::new(2.0, t.focus));
        }
    }
    let now = f64::from(*value);
    response.widget_info(|| WidgetInfo::slider(enabled, now, name));
    response
}

/// A Carbon radio button that sets `current` to `alternative`.
pub fn radio_value<V: PartialEq>(
    ui: &mut Ui,
    current: &mut V,
    alternative: V,
    text: impl Into<WidgetText>,
) -> Response {
    let text = text.into();
    let label = text.text().to_owned();
    let checked = *current == alternative;
    let mut response = choice(ui, text, checked, (RADIO, 13), paint_radio);
    if response.clicked() && !checked {
        *current = alternative;
        response.mark_changed();
    }
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, checked, &label));
    response
}

/// A Carbon content switcher of icons, for `current`: one of `choices`, each an icon and what it
/// is called, which is said under the pointer. Where each is.
pub fn icon_switcher<V: PartialEq + Copy, const N: usize>(
    ui: &mut Ui,
    current: &mut V,
    choices: [(V, Icon, &str); N],
) -> [Rect; N] {
    const SIDE: f32 = 32.0;
    const CORNER: u8 = 4;
    let (all, _) = ui.allocate_exact_size(vec2(SIDE * N as f32, SIDE), Sense::hover());
    let id = ui.scope_id().with(("switcher", choices[0].2));
    let (t, enabled) = (of(ui), ui.is_enabled());
    let mut n = 0;
    let mut before_picked = true;
    let rects = choices.map(|(choice, icon, name)| {
        let left = all.left() + n as f32 * SIDE;
        let rect = Rect::from_min_size(Pos2::new(left, all.top()), Vec2::splat(SIDE));
        let round = |is: bool| if is { CORNER } else { 0 };
        let (west, east) = (round(n == 0), round(n + 1 == N));
        n += 1;
        let mut response = ui.interact(rect, id.with(name), Sense::click());
        if response.clicked() && *current != choice {
            *current = choice;
            response.mark_changed();
        }
        let picked = *current == choice;
        let (ground, ink) = match (enabled, picked) {
            (true, true) => (t.layer_selected_inverse, t.text_inverse),
            (true, false) if response.hovered() => (t.background_hover, t.icon_primary),
            (true, false) => (Color32::TRANSPARENT, t.icon_primary),
            (false, true) => (t.layer_selected_01, t.icon_disabled),
            (false, false) => (Color32::TRANSPARENT, t.icon_disabled),
        };
        let p = painter(ui);
        p.rect_filled(rect, CornerRadius { nw: west, sw: west, ne: east, se: east }, ground);
        // A line parts two of which neither has a ground of its own.
        if !picked && !before_picked {
            p.vline(left, rect.y_range().shrink(8.0), Stroke::new(1.0, t.border_subtle_01));
        }
        before_picked = picked;
        paint_icon(&p, Rect::from_center_size(rect.center(), Vec2::splat(16.0)), icon, ink);
        if response.has_focus() {
            focus_ring(&p, t, rect, false);
        }
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, picked, name));
        response.hint(name);
        rect
    });
    let edge = Stroke::new(1.0, if enabled { t.border_inverse } else { t.icon_disabled });
    painter(ui).rect_stroke(all, CornerRadius::same(CORNER), edge, StrokeKind::Inside);
    rects
}

/// Carbon's line tabs, for `current`: one of `choices`, each what it is called. Where each is.
pub fn tabs<V: PartialEq + Copy>(ui: &mut Ui, current: &mut V, choices: &[(V, &str)]) -> Vec<Rect> {
    const HEIGHT: f32 = 40.0;
    const PAD: f32 = 16.0;
    let t = of(ui);
    let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    let id = ui.scope_id().with("tabs");
    let p = painter(ui);
    p.hline(all.x_range(), all.bottom() - 1.0, Stroke::new(2.0, t.border_subtle_01));
    let mut left = all.left();
    let tab = |&(choice, name): &(V, &str)| {
        // As wide as it is when it is open, so that none moves when another is opened.
        let wide = p.layout_no_wrap(name.to_owned(), semibold(BODY), t.text_primary).size().x;
        let rect =
            Rect::from_min_size(Pos2::new(left, all.top()), vec2(wide.ceil() + 2.0 * PAD, HEIGHT));
        left = rect.right() + 1.0;
        let response = ui.interact(rect, id.with(name), Sense::click());
        if response.clicked() {
            *current = choice;
        }
        let open = *current == choice;
        let (font, ink) = match (open, response.hovered()) {
            (true, _) => (semibold(BODY), t.text_primary),
            (false, true) => (sans(BODY), t.text_primary),
            (false, false) => (sans(BODY), t.text_secondary),
        };
        p.text(
            Pos2::new(rect.left() + PAD, rect.center().y),
            egui::Align2::LEFT_CENTER,
            name,
            font,
            ink,
        );
        if open || response.hovered() {
            let line = Stroke::new(2.0, if open { t.interactive } else { t.border_strong_01 });
            p.hline(rect.x_range(), rect.bottom() - 1.0, line);
        }
        if response.has_focus() {
            focus_ring(&p, t, rect, false);
        }
        response.widget_info(|| WidgetInfo::selected(Role::Tab, true, open, name));
        rect
    };
    choices.iter().map(tab).collect()
}

/// One of [`small_tabs`]: what it opens, its icon and its name. While it is open its line and its icon
/// have the colour `hue`.
pub struct SmallTab<'a, V> {
    pub value: V,
    pub icon: Icon,
    pub name: &'a str,
    pub hue: Color32,
}

/// Carbon's line tabs, of the small size that is for panels, for `current`: each its name and after
/// that its icon. Where there is not the room for all of the names each is its icon alone, all of one
/// width, and its name is said under the pointer. They never take more than the room there is. Where
/// each is.
pub fn small_tabs<V: PartialEq + Copy>(
    ui: &mut Ui,
    current: &mut V,
    tabs: &[SmallTab<'_, V>],
) -> Vec<(V, Rect)> {
    const HEIGHT: f32 = 32.0;
    const PAD: f32 = 12.0;
    const GAP: f32 = 8.0;
    let t = of(ui);
    let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    let id = ui.scope_id().with("small tabs");
    let p = painter(ui);
    p.hline(all.x_range(), all.bottom() - 1.0, Stroke::new(2.0, t.border_subtle_01));
    // As wide as it is when it is open, so that none moves when another is opened.
    let wide = |tab: &SmallTab<'_, V>| {
        let name = p.layout_no_wrap(tab.name.to_owned(), semibold(BODY), t.text_primary);
        (2.0 * PAD + name.size().x + GAP + 16.0).ceil()
    };
    let named: Vec<f32> = tabs.iter().map(wide).collect();
    let names = named.iter().sum::<f32>() <= all.width();
    let mut left = all.left();
    let each = all.width() / tabs.len().max(1) as f32;
    let tab = |(tab, wide): (&SmallTab<'_, V>, f32)| {
        let size = vec2(if names { wide } else { each }, HEIGHT);
        let rect = Rect::from_min_size(Pos2::new(left, all.top()), size);
        left = rect.right();
        let response = ui.interact(rect, id.with(tab.name), Sense::click());
        if response.clicked() {
            *current = tab.value;
        }
        let (open, hot) = (*current == tab.value, response.hovered());
        let (font, ink) = match (open, hot) {
            (true, _) => (semibold(BODY), t.text_primary),
            (false, true) => (sans(BODY), t.text_primary),
            (false, false) => (sans(BODY), t.text_secondary),
        };
        if hot && !open {
            p.rect_filled(rect, CornerRadius::ZERO, t.background_hover);
        }
        let mut at = rect.center();
        if names {
            let left = Pos2::new(rect.left() + PAD, at.y);
            p.text(left, egui::Align2::LEFT_CENTER, tab.name, font, ink);
            at.x = rect.right() - PAD - 8.0;
        }
        let ink = if open { tab.hue } else { ink };
        paint_icon(&p, Rect::from_center_size(at, Vec2::splat(16.0)), tab.icon, ink);
        if open || hot {
            let line = Stroke::new(2.0, if open { tab.hue } else { t.border_strong_01 });
            p.hline(rect.x_range(), rect.bottom() - 1.0, line);
        }
        if response.has_focus() {
            focus_ring(&p, t, rect, false);
        }
        response.widget_info(|| WidgetInfo::selected(Role::Tab, true, open, tab.name));
        if !names {
            response.hint(tab.name);
        }
        (tab.value, rect)
    };
    tabs.iter().zip(named).map(tab).collect()
}

/// The most of the window's width a dropdown's list takes for a long entry.
const LIST_MAX: f32 = 480.0;
/// Right of an option's text: a gap and the checkmark of the one selected, which is where
/// the field has its chevron.
const LIST_MARK: f32 = 8.0 + 16.0;

/// How much narrower than a dropdown the room for its text is.
pub const DROPDOWN_REST: f32 = 2.0 * 8.0 + LIST_MARK;

/// An item of a Carbon dropdown's list: secondary text that turns primary under the pointer,
/// the selected one on `layer-selected` with a checkmark at the right. Set as the field the
/// list is of is -- its text, its inset ([`Dropdown`]) -- so that the two line up, and never
/// cut off: the list is as wide as its longest entry, up to [`LIST_MAX`].
pub fn option<V: PartialEq>(
    ui: &mut Ui,
    current: &mut V,
    value: V,
    text: impl Into<WidgetText>,
) -> Response {
    let mut response = option_with(ui, *current == value, text, Extra::default());
    if response.clicked() && *current != value {
        *current = value;
        response.mark_changed();
    }
    response
}

/// What there can be more to an entry of a list than its text.
#[derive(Clone, Copy, Debug, Default)]
pub struct Extra<'a> {
    /// The arrow keys are at it.
    pub lit: bool,
    /// None of the list is ever selected: there need not be room for the checkmark.
    pub plain: bool,
    /// A small tag at its right, what is on it and its colours.
    pub tag: Option<(&'a str, Tag)>,
}

/// The height of a small tag, how far what is on it is from its ends, and how far it is from the
/// text of its entry.
const TAG_H: f32 = 18.0;
const TAG_PAD: f32 = 8.0;
const TAG_GAP: f32 = 8.0;

/// How much of an entry's width its tag takes.
pub fn beside_tag(ui: &Ui, says: &str) -> f32 {
    let galley = ui.painter().layout_no_wrap(says.to_owned(), sans(LABEL), Color32::PLACEHOLDER);
    TAG_GAP + galley.size().x + 2.0 * TAG_PAD
}

/// An [`option`] by whether it is the `selected` one, with what else there is to it.
pub fn option_with(
    ui: &mut Ui,
    selected: bool,
    text: impl Into<WidgetText>,
    extra: Extra<'_>,
) -> Response {
    let t = of(ui);
    let text = text.into();
    let label = match extra.tag {
        Some((tag, _)) => format!("{}, {tag}", text.text()),
        None => text.text().to_owned(),
    };
    let pad = ui.spacing().button_padding.x;
    let tag = extra.tag.map(|(says, look)| {
        let galley = ui.painter().layout_no_wrap(says.to_owned(), sans(LABEL), look.text);
        (galley.size().x + 2.0 * TAG_PAD, galley, look)
    });
    let beside = tag.as_ref().map_or(0.0, |(wide, ..)| TAG_GAP + wide);
    let most = LIST_MAX - beside;
    let mark = if extra.plain { 0.0 } else { LIST_MARK };
    let galley = text.into_galley(ui, Some(TextWrapMode::Truncate), most, TextStyle::Button);
    let natural = pad + galley.size().x + beside + mark + pad;
    let height = ui.spacing().interact_size.y;
    let size = vec2(across(ui, natural), height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let hot = response.hovered() || extra.lit;
        let fill = match (selected, hot) {
            (true, true) => t.layer_selected_hover_01,
            (true, false) => t.layer_selected_01,
            (false, true) => t.layer_hover_01,
            (false, false) => Color32::TRANSPARENT,
        };
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::ZERO, fill);
        // A line parts it from the one above, unless one of the two has a ground of its own.
        let above = Id::unique(("option above", ui.scope_id()));
        let stands_out = selected || hot;
        let was: Option<(f32, bool)> = ui.data(|d| d.get_temp(above));
        if !stands_out && was.is_some_and(|(y, out)| !out && (y - rect.top()).abs() < 0.5) {
            let across = rect.x_range().shrink(pad);
            p.hline(across, rect.top() + 0.5, Stroke::new(1.0, t.border_subtle_01));
        }
        ui.data_mut(|d| d.insert_temp(above, (rect.bottom(), stands_out)));
        let ink = if selected || hot { t.text_primary } else { t.text_secondary };
        let at = Pos2::new(rect.left() + pad, rect.center().y - galley.size().y / 2.0);
        p.galley(at, galley, ink);
        if let Some((wide, says, look)) = tag {
            let right = rect.right() - pad - mark;
            let at = Pos2::new(right - wide, rect.center().y - TAG_H / 2.0);
            let at = Rect::from_min_size(at, vec2(wide, TAG_H));
            paint_tag(p, at, look.background);
            paint_centred(p, at.left() + TAG_PAD, at.center().y, says, 0.0, look.text);
        }
        if selected {
            let c = Pos2::new(rect.right() - pad - 8.0, rect.center().y);
            paint_icon(
                p,
                Rect::from_center_size(c, Vec2::splat(16.0)),
                Icon::Checkmark,
                t.icon_primary,
            );
        }
        if response.has_focus() {
            focus_ring(p, t, rect, false);
        }
    }
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, enabled, selected, &label));
    response
}

/// A Carbon dropdown: a field with the selected entry and a chevron, a line under it, and the
/// list below it, of [`option`]s, its entries where the field has its own.
#[must_use = "show it with .show(ui, …)"]
pub struct Dropdown {
    id_salt: Id,
    selected: WidgetText,
    width: f32,
    height: f32,
    pad: Option<f32>,
    font: f32,
    inline: bool,
    in_menu: bool,
    several: bool,
    list: Option<Vec2>,
}

impl Dropdown {
    /// `selected` is set in the dropdown's own font, unless it says what it is set in.
    pub fn new(
        id_salt: impl std::hash::Hash + std::fmt::Debug,
        selected: impl Into<WidgetText>,
    ) -> Dropdown {
        Dropdown {
            id_salt: Id::unique(id_salt),
            selected: selected.into(),
            width: 160.0,
            height: 24.0,
            pad: None,
            font: BODY,
            inline: false,
            in_menu: false,
            several: false,
            list: None,
        }
    }

    pub fn width(mut self, width: f32) -> Dropdown {
        // What is left of a row that something else is in may be less than nothing.
        self.width = width.max(0.0);
        self
    }

    /// The height of the field and of each entry.
    pub fn height(mut self, height: f32) -> Dropdown {
        self.height = height;
        self
    }

    /// The inset of the text, in the field as in the list, where it is not that of a field of its
    /// height.
    pub fn pad(mut self, pad: f32) -> Dropdown {
        self.pad = Some(pad);
        self
    }

    pub fn font(mut self, size: f32) -> Dropdown {
        self.font = size;
        self
    }

    /// Carbon's inline dropdown: no ground until the pointer is on it, and no line.
    pub fn inline(mut self) -> Dropdown {
        self.inline = true;
        self
    }

    /// One in a [`menu`] or a [`submenu`], which stay open while its list is, and after.
    pub fn in_menu(mut self) -> Dropdown {
        self.in_menu = true;
        self
    }

    /// A list with more than one thing to set, as checkboxes: it stays open until there is a click
    /// beside it.
    pub fn several(mut self) -> Dropdown {
        self.several = true;
        self
    }

    /// A list of another width than the field, for entries that show more than a name; and how high
    /// it is at the most.
    pub fn list(mut self, size: Vec2) -> Dropdown {
        self.list = Some(size);
        self
    }

    /// How wide an inline one has to be for `text`.
    pub fn inline_width(ui: &Ui, text: &str, pad: f32, font: f32) -> f32 {
        let galley = ui.painter().layout_no_wrap(text.to_owned(), sans(font), Color32::WHITE);
        pad + galley.size().x.ceil() + LIST_MARK + pad
    }

    /// The field; `list` adds the entries while it is open, and a click on one closes it.
    pub fn show(self, ui: &mut Ui, list: impl FnOnce(&mut Ui)) -> Response {
        self.show_under(ui, |_| (), |ui, ()| list(ui))
    }

    /// The same with something over the entries that stays there while they are scrolled: what they
    /// are searched by.
    pub fn show_under<H>(
        self,
        ui: &mut Ui,
        head: impl FnOnce(&mut Ui) -> H,
        list: impl FnOnce(&mut Ui, H),
    ) -> Response {
        let t = of(ui);
        let pad = self.pad.unwrap_or(if self.inline { 8.0 } else { field_pad(self.height) });
        let (rect, _) = ui.allocate_exact_size(vec2(self.width, self.height), Sense::hover());
        let response = ui.interact(rect, ui.scope_id().with(self.id_salt), Sense::click());
        let list_id = egui::Popup::default_response_id(&response);
        let mut open = if self.in_menu {
            let was = ui.data(|d| d.get_temp(list_id)).unwrap_or(false);
            // The field closes the list it opened.
            was != response.clicked()
        } else {
            egui::Popup::is_id_open(ui.ctx(), list_id)
        };
        let enabled = ui.is_enabled();
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let hot = enabled && (response.hovered() || open);
            // On a layer -- a modal -- a field is of the layer above it.
            let raised = is_on_layer(ui);
            let fill = match (self.inline, hot, raised) {
                (true, false, _) => Color32::TRANSPARENT,
                (true, true, _) => t.background_hover,
                (false, false, false) => t.field_01,
                (false, true, false) => t.field_hover_01,
                (false, false, true) => t.field_02,
                (false, true, true) => t.field_hover_02,
            };
            p.rect_filled(rect, CornerRadius::ZERO, fill);
            let ink = if enabled { t.text_primary } else { t.text_disabled };
            let room = (rect.width() - 2.0 * pad - LIST_MARK).max(8.0);
            let selected = match &self.selected {
                WidgetText::Text(text) => RichText::new(text).font(sans(self.font)).into(),
                set => set.clone(),
            };
            let cut = Some(TextWrapMode::Truncate);
            let galley = selected.into_galley(ui, cut, room, TextStyle::Button);
            let at = Pos2::new(rect.left() + pad, rect.center().y - galley.size().y / 2.0);
            p.galley(at, galley, ink);
            let centre = Pos2::new(rect.right() - pad - 8.0, rect.center().y);
            let icon = if enabled { t.icon_primary } else { t.icon_disabled };
            paint_chevron(&p, centre, if open { PI } else { 0.0 }, icon);
            if response.has_focus() || (open && !self.inline) {
                focus_ring(&p, t, rect, false);
            } else if !self.inline {
                underline(ui, rect);
            }
        }
        let selected = self.selected.text();
        response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, enabled, selected));
        let (font, height) = (self.font, self.height.max(24.0));
        let frame = egui::Frame::new().fill(t.layer_01).shadow(ui.visuals().popup_shadow);
        let width = self.list.map_or(rect.width(), |size| size.x);
        let popup = egui::Popup::menu(&response).frame(frame).gap(0.0).width(width);
        // egui keeps one menu open at a time, which is the one this is in. A list in that is
        // open by itself, and for the menu a submenu of it: a click on an entry is not one
        // beside the menu, which would close it.
        let popup = if self.in_menu { popup.open_bool(&mut open) } else { popup };
        let popup = match self.several {
            true => popup.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
            false => popup,
        };
        let shown = popup.show(|ui| {
            ui.spacing_mut().button_padding.x = pad;
            ui.spacing_mut().interact_size.y = height;
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.style_mut().text_styles.insert(TextStyle::Button, sans(font));
            let most = self.list.map_or(ui.spacing().combo_height, |size| size.y);
            on_layer(ui);
            let head = head(ui);
            // egui gives a list some 400 at first, and it would stay at that.
            let least = self.list.map_or(64.0, |size| size.y);
            let area = egui::ScrollArea::vertical().max_height(most).min_scrolled_height(least);
            area.show(ui, |ui| {
                ui.set_min_width(width);
                list(ui, head);
            });
        });
        if self.in_menu {
            if shown.is_some() {
                egui::containers::menu::MenuState::from_ui(ui, |s, _| s.open_item = Some(list_id));
            }
            ui.data_mut(|d| d.insert_temp(list_id, open));
        }
        response
    }
}

/// A value within bounds, as [`f32::clamp`] has it, but for that panicking where the least is over the
/// most: where a window is that small, it is the least.
pub fn between(value: f32, least: f32, most: f32) -> f32 {
    value.min(most).max(least)
}

/// The `n` entries of a long list in a [`Dropdown`]: `add` makes those in sight, each as tall
/// as an entry is, and the rest only take their room.
pub fn long_list(ui: &mut Ui, n: usize, mut add: impl FnMut(&mut Ui, usize)) {
    let height = ui.spacing().interact_size.y;
    let top = ui.cursor().top();
    let clip = ui.clip_rect();
    let at = |y: f32| ((y - top) / height).clamp(0.0, n as f32);
    let (first, end) = (at(clip.top()).floor() as usize, at(clip.bottom()).ceil() as usize);
    ui.add_space(first as f32 * height);
    // An entry is known by its place in the list, in sight or not.
    ui.skip_ahead_auto_ids(first);
    for i in first..end.min(n) {
        add(ui, i);
    }
    ui.add_space((n - end.min(n)) as f32 * height);
}

/// Room `natural` wide, or as wide as what it is in: in a menu or a list, all items are as
/// wide as the widest. The first time one is shown egui only measures it, offering a width
/// of its own choosing, which nothing is to take.
fn across(ui: &Ui, natural: f32) -> f32 {
    if ui.is_sizing_pass() {
        natural
    } else {
        ui.available_width().max(natural)
    }
}

/// Carbon's menus reach from edge to edge; what is in them is inset by itself.
fn menu_style(style: &mut Style) {
    egui::containers::menu::menu_style(style);
    style.spacing.menu_margin = Margin::symmetric(0, 4);
    style.spacing.item_spacing.y = 0.0;
}

/// The menu a button opens: closed by a click beside it, so that several of the choices in
/// it can be made at once. An item that does something closes it with `ui.close()`.
pub fn menu(button: &Response) -> egui::Popup<'_> {
    egui::Popup::menu(button)
        .style(menu_style)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
}

/// A menu with fields in it, beside the button that opens it: it stays open, `open`, while they
/// are used, the list of a dropdown among them too, until a click beside it or Escape.
pub fn field_menu(button: &Response, open: &mut bool, add: impl FnOnce(&mut Ui)) {
    if button.clicked() {
        *open = !*open;
    }
    // egui keeps one menu open at a time, which is the list's while that is open. This one is
    // kept by `open` instead, and a click beside it closes the list first.
    let list_open = egui::Popup::is_any_open(&button.ctx);
    let shown = egui::Popup::menu(button)
        .style(menu_style)
        .open_bool(open)
        .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
        .show(|ui| {
            on_layer(ui);
            add(ui);
        });
    if shown.is_some_and(|s| s.response.clicked_elsewhere()) && !button.clicked() && !list_open {
        *open = false;
    }
}

/// The menu a right click on `of` opens.
pub fn context_menu(of: &Response) -> egui::Popup<'_> {
    egui::Popup::context_menu(of)
        .style(menu_style)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
}

/// Carbon's tooltips, instead of egui's: the inverse of the ground, the text inset.
pub trait Hint: Sized {
    /// Said under the pointer.
    fn hint(self, text: impl Into<Name>) -> Self;
    /// Said under the pointer while it is disabled: why.
    fn hint_disabled(self, text: impl Into<String>) -> Self;
    /// The same with more in it than a text: what `add` puts there. It is drawn in the other theme, as
    /// the ground of all that is said under the pointer is the inverse of this one's.
    fn hint_ui(self, add: impl FnOnce(&mut Ui)) -> Self;
}

fn hints_above() -> Id {
    Id::unique("hints are above")
}

/// Whether what is hinted at from here on is said above it, for what is under it to stay in sight.
/// Beside it where there is no room for that.
pub fn say_above(ctx: &Context, yes: bool) {
    ctx.data_mut(|d| d.insert_temp(hints_above(), yes));
}

fn placed(mut tip: egui::Tooltip<'_>) -> egui::Tooltip<'_> {
    const ELSE: [egui::RectAlign; 3] =
        [egui::RectAlign::TOP_END, egui::RectAlign::RIGHT_START, egui::RectAlign::RIGHT_END];
    if tip.popup.ctx().data(|d| d.get_temp(hints_above())) == Some(true) {
        tip.popup = tip.popup.align(egui::RectAlign::TOP_START).align_alternatives(&ELSE);
    }
    tip
}

/// The ground that is under what is said in [`Hint::hint_ui`], in which `ui` is.
pub fn hint_ground(ui: &Ui) -> Color32 {
    tokens(!ui.visuals().dark_mode).background_inverse
}

/// `tip` as Carbon has a tooltip, in the place where it is to be.
fn inverse<'a>(t: &Tokens, tip: egui::Tooltip<'a>) -> egui::Tooltip<'a> {
    let mut tip = placed(tip);
    let frame = egui::Frame::new()
        .fill(t.background_inverse)
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(16, 8));
    tip.popup = tip.popup.frame(frame);
    tip
}

fn tooltip(ctx: &Context, tip: egui::Tooltip<'_>, text: &Name) {
    let t = tokens(ctx.theme() == Theme::Dark);
    inverse(t, tip).show(|ui| {
        ui.set_max_width(ui.spacing().tooltip_width - 32.0);
        let font = TextStyle::Body.resolve(ui.style());
        ui.label(text.job_on(&font, t.text_inverse, t.background_inverse));
    });
}

/// One that is there now, at the pointer: for what is painted and is no widget.
pub fn hint_at_pointer(ui: &Ui, id: egui::Id, text: &Name) {
    let tip =
        egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), id, egui::PopupAnchor::Pointer);
    tooltip(ui.ctx(), tip.gap(12.0), text);
}

/// `response` as if it were of `rect` alone: what is said under it then is beside that, where it is
/// for much that is painted.
pub fn only_at(response: &Response, rect: Rect) -> Response {
    Response { rect, interact_rect: rect, ..response.clone() }
}

/// A line in the tooltip of a chart: what it says, of what, and the colour that has there.
#[derive(Clone, Debug)]
pub struct TipLine {
    pub label: String,
    pub value: Name,
    pub colour: Option<Color32>,
}

/// The tooltip of Carbon Charts, beside the pointer: a line for each thing there is to say of what is
/// under it, on a layer. Where it is.
pub fn chart_tooltip(ui: &Ui, id: Id, lines: &[TipLine]) -> Option<Rect> {
    const PAD: f32 = 4.0;
    const LINE: f32 = 24.0;
    const BAR: f32 = 4.0;
    const BETWEEN: f32 = 14.0;
    const MOST: f32 = 360.0;
    let t = of(ui);
    let shadow = egui::Shadow { offset: [0, 1], blur: 6, spread: 0, color: alpha(0x000000, 51) };
    let anchor = egui::PopupAnchor::Pointer;
    let tip = egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), id, anchor);
    let mut tip = tip.gap(10.0);
    let beside = [egui::RectAlign::LEFT, egui::RectAlign::TOP, egui::RectAlign::BOTTOM];
    tip.popup = tip.popup.frame(egui::Frame::new().fill(t.layer_02).shadow(shadow));
    tip.popup = tip.popup.align(egui::RectAlign::RIGHT).align_alternatives(&beside);
    let shown = tip.show(|ui| {
        let font = condensed(LABEL);
        let set = |line: &TipLine| {
            let value = line.value.fitted(ui.ctx(), &font, MOST);
            let value = value.job_on(&font, t.text_primary, t.layer_02);
            let value = ui.fonts_mut(|f| f.layout_job(value));
            let p = ui.painter();
            (p.layout_no_wrap(line.label.clone(), font.clone(), t.text_primary), value)
        };
        let set: Vec<_> = lines.iter().map(set).collect();
        let indent = |line: &TipLine| PAD + if line.colour.is_some() { BAR } else { 0.0 };
        let wide = lines.iter().zip(&set).map(|(line, (label, value))| {
            indent(line) + label.size().x + BETWEEN + value.size().x + PAD
        });
        let size = vec2(wide.fold(0.0, f32::max).ceil(), LINE * lines.len() as f32);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let p = ui.painter();
        for (i, (line, (label, value))) in lines.iter().zip(set).enumerate() {
            let top = rect.top() + i as f32 * LINE;
            let row = Rect::from_min_size(Pos2::new(rect.left(), top), vec2(rect.width(), LINE));
            if let Some(colour) = line.colour {
                p.rect_filled(row.with_max_x(row.left() + BAR), CornerRadius::ZERO, colour);
            }
            let y = row.center().y;
            let left = row.left() + indent(line);
            let right = row.right() - PAD - value.size().x;
            p.galley(Pos2::new(left, y - label.size().y / 2.0), label, t.text_primary);
            p.galley(Pos2::new(right, y - value.size().y / 2.0), value, t.text_primary);
            if i > 0 {
                p.hline(row.x_range(), top, Stroke::new(1.0, t.layer_accent_01));
            }
        }
        rect
    });
    shown.map(|shown| shown.inner)
}

impl Hint for Response {
    fn hint(self, text: impl Into<Name>) -> Response {
        let name = text.into();
        let text = name.text();
        // As egui's own tooltips do: said to a screen reader too, and the name of a button
        // that has only an icon.
        if self.ctx.has_accesskit_node(self.id) {
            self.ctx.accesskit_node_builder(self.id, |node| {
                if node.description().is_none() {
                    node.set_description(text);
                }
                if node.role() != egui::accesskit::Role::Label
                    && node.labelled_by().is_empty()
                    && node.label().is_none_or(str::is_empty)
                {
                    node.set_label(text);
                }
            });
        }
        tooltip(&self.ctx, egui::Tooltip::for_enabled(&self), &name);
        self
    }

    fn hint_disabled(self, text: impl Into<String>) -> Response {
        tooltip(&self.ctx, egui::Tooltip::for_disabled(&self), &Name::plain(text));
        self
    }

    fn hint_ui(self, add: impl FnOnce(&mut Ui)) -> Response {
        let dark = self.ctx.theme() == Theme::Dark;
        inverse(tokens(dark), egui::Tooltip::for_enabled(&self)).show(|ui| {
            ui.set_style(ui.ctx().style_of(if dark { Theme::Light } else { Theme::Dark }));
            ui.set_max_width(ui.spacing().tooltip_width - 32.0);
            add(ui);
        });
        self
    }
}

/// What is before the text of an item of a menu.
enum Lead {
    Nothing,
    Dot(Swatch),
    /// Room for an icon, which is put there by who asked for it.
    Icon,
    /// Room for the checkmark of what is picked.
    Pick,
    /// Nothing, for what removes something: Carbon's danger, under the pointer.
    Danger,
}

/// An item of a Carbon menu, as wide as the menu: `lead`, then its text, and a caret if it
/// opens a menu of its own.
fn menu_row(ui: &mut Ui, text: impl Into<WidgetText>, lead: Lead, submenu: bool) -> Response {
    let t = of(ui);
    let pad = MENU_INSET;
    let text = text.into();
    let label = text.text().to_owned();
    let whole = Some(TextWrapMode::Extend);
    let galley = text.into_galley(ui, whole, f32::INFINITY, TextStyle::Button);
    let dot = match lead {
        Lead::Nothing | Lead::Danger => 0.0,
        Lead::Dot(_) => 8.0 + 8.0,
        Lead::Icon | Lead::Pick => 16.0 + 8.0,
    };
    let mark = if submenu { 8.0 + 16.0 } else { 0.0 };
    let natural = pad + dot + galley.size().x + mark + pad;
    let size = vec2(across(ui, natural.max(MENU_LEAST)), MENU_ROW);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let enabled = ui.is_enabled();
        let open = submenu && {
            let id = egui::containers::menu::SubMenu::id_from_widget_id(response.id);
            egui::containers::menu::MenuState::from_ui(ui, |s, _| s.open_item == Some(id))
        };
        let hot = enabled && (response.hovered() || open);
        let p = painter(ui);
        let danger = matches!(lead, Lead::Danger);
        if hot {
            let ground = if danger { t.button_danger } else { t.layer_hover_01 };
            p.rect_filled(rect, CornerRadius::ZERO, ground);
        }
        let ink = match (enabled, hot) {
            (false, _) => t.text_disabled,
            (true, true) if danger => t.text_on_color,
            (true, true) => t.text_primary,
            (true, false) => t.text_secondary,
        };
        if let Lead::Dot(swatch) = lead {
            swatch.dot(&p, Pos2::new(rect.left() + pad + 4.0, rect.center().y), 4.0);
        }
        let x = rect.left() + pad + dot;
        p.galley(Pos2::new(x, rect.center().y - galley.size().y / 2.0), galley, ink);
        if submenu {
            let c = Pos2::new(rect.right() - pad - 8.0, rect.center().y);
            paint_icon(&p, Rect::from_center_size(c, Vec2::splat(16.0)), Icon::CaretRight, ink);
        }
        if response.has_focus() {
            focus_ring(&p, t, rect, false);
        }
    }
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::MenuItem, enabled, &label));
    response
}

/// The inset of everything in a menu, and the height of its items: Carbon's small.
pub const MENU_INSET: f32 = 16.0;
const MENU_ROW: f32 = 32.0;
/// Carbon's narrowest menu.
const MENU_LEAST: f32 = 160.0;

/// An item of a Carbon menu.
pub fn menu_item(ui: &mut Ui, text: &str) -> Response {
    menu_row(ui, text, Lead::Nothing, false)
}

/// One that removes something: red under the pointer, for what a click does to be said before it.
pub fn menu_danger_item(ui: &mut Ui, text: &str) -> Response {
    menu_row(ui, text, Lead::Danger, false)
}

/// One with an icon before its text, which `paint` draws where it is told to.
pub fn menu_icon_item(
    ui: &mut Ui,
    text: impl Into<WidgetText>,
    paint: impl FnOnce(&Ui, Rect),
) -> Response {
    let response = menu_row(ui, text, Lead::Icon, false);
    if ui.is_rect_visible(response.rect) {
        let at = Pos2::new(response.rect.left() + MENU_INSET + 8.0, response.rect.center().y);
        paint(ui, Rect::from_center_size(at, Vec2::splat(16.0)));
    }
    response
}

/// A colour to pick in a Carbon menu: a dot of it before its name, and a checkmark at the end of
/// the one that is picked.
pub fn menu_colour(ui: &mut Ui, name: &str, colour: Color32, picked: bool) -> Response {
    let response = menu_row(ui, name, Lead::Dot(colour.into()), false);
    if picked && ui.is_rect_visible(response.rect) {
        let at = Pos2::new(response.rect.right() - 16.0, response.rect.center().y);
        let at = Rect::from_center_size(at, Vec2::splat(16.0));
        paint_icon(&painter(ui), at, Icon::Checkmark, of(ui).icon_primary);
    }
    response
}

/// One of several to choose from in a Carbon menu: a checkmark before the one it is at.
pub fn menu_radio(ui: &mut Ui, text: &str, picked: bool) -> Response {
    let response = menu_row(ui, text, Lead::Pick, false);
    if picked && ui.is_rect_visible(response.rect) {
        let at = Pos2::new(response.rect.left() + MENU_INSET + 8.0, response.rect.center().y);
        let at = Rect::from_center_size(at, Vec2::splat(16.0));
        paint_icon(&painter(ui), at, Icon::Checkmark, of(ui).icon_primary);
    }
    response
}

/// An item of a Carbon menu that opens a menu beside it, `swatch` a dot before its text.
pub fn submenu<R>(
    ui: &mut Ui,
    text: impl Into<WidgetText>,
    swatch: Option<Swatch>,
    add: impl FnOnce(&mut Ui) -> R,
) -> Response {
    let response = menu_row(ui, text, swatch.map_or(Lead::Nothing, Lead::Dot), true);
    let config = egui::containers::menu::MenuConfig::new()
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .style(menu_style);
    egui::containers::menu::SubMenu::new().config(config).show(ui, &response, add);
    response
}

/// The line between two parts of a menu.
pub fn menu_divider(ui: &mut Ui) {
    let size = vec2(across(ui, MENU_LEAST), 9.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let stroke = Stroke::new(1.0, of(ui).border_subtle_01);
    ui.painter().hline(rect.x_range(), rect.center().y, stroke);
}

/// Carbon's search field, `height` tall: a magnifier, the text, a close button to clear it
/// while there is text; a line under it, or the focus around it. Escape clears it too, and is for
/// what it is in once there is nothing to clear. The text edit is given `id_salt`, so that what is
/// around it cannot change its id and take its focus.
pub fn search(ui: &mut Ui, text: &mut String, id_salt: &str, hint: &str, height: f32) -> Response {
    let t = of(ui);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let hot = ui.rect_contains_pointer(rect);
    let fill = match (hot, is_on_layer(ui)) {
        (false, false) => t.field_01,
        (true, false) => t.field_hover_01,
        (false, true) => t.field_02,
        (true, true) => t.field_hover_02,
    };
    ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
    let icon =
        Rect::from_center_size(Pos2::new(rect.left() + 16.0, rect.center().y), Vec2::splat(16.0));
    paint_icon(ui.painter(), icon, Icon::Search, t.icon_secondary);
    let mut text_rect = rect;
    text_rect.min.x += 32.0;
    text_rect.max.x -= height;
    let edit = egui::TextEdit::singleline(text)
        .id_salt(id_salt)
        .frame(egui::Frame::NONE)
        .hint_text(RichText::new(hint).color(t.text_placeholder))
        .align(egui::Align2::LEFT_CENTER)
        .min_size(vec2(0.0, height))
        .desired_width(text_rect.width());
    let mut response = ui.put(text_rect, edit);
    if response.lost_focus()
        && !text.is_empty()
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        text.clear();
        response.mark_changed();
        response.request_focus();
    }
    if !text.is_empty() {
        let r = Rect::from_min_max(Pos2::new(rect.right() - height, rect.top()), rect.max);
        let id = ui.scope_id().with((id_salt, "clear"));
        if icon_button_at(ui, r, id, Icon::Close).hint(tr!("common-clear-search.hint")).clicked() {
            text.clear();
            response.mark_changed();
            response.request_focus();
        }
    }
    if response.has_focus() {
        focus_ring(ui.painter(), t, rect, false);
    } else {
        underline(ui, rect);
    }
    response
}

/// Carbon's text input, `size` large, without its label: the text, or `hint` in its place
/// while there is none; a line under it, or the focus around it. The text edit is given
/// `id_salt`, so that what is around it cannot change its id and take its focus.
pub fn text_field(
    ui: &mut Ui,
    text: &mut String,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    hint: &str,
    size: Vec2,
) -> Response {
    name_field(ui, text, id_salt, hint, size, |text| text.into())
}

/// Carbon's outline of a field with something wrong in it, which its hint says.
pub fn mark_invalid(ui: &Ui, rect: Rect) {
    let stroke = Stroke::new(2.0, of(ui).support_error);
    ui.painter().rect_stroke(rect, CornerRadius::ZERO, stroke, StrokeKind::Inside);
}

/// A [`text_field`] for a password: what is written in it is not seen.
pub fn secret_field(
    ui: &mut Ui,
    text: &mut String,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    hint: &str,
    size: Vec2,
) -> Response {
    field(ui, text, id_salt, hint, size, None)
}

/// A [`text_field`] for what is, or can be, an alias: `name` says what of the text is one, which
/// is in italics there too.
pub fn name_field(
    ui: &mut Ui,
    text: &mut String,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    hint: &str,
    size: Vec2,
    name: impl Fn(&str) -> Name,
) -> Response {
    field(ui, text, id_salt, hint, size, Some(&name))
}

/// A field for one line of text, set as `name` says, or hidden where there is none.
fn field(
    ui: &mut Ui,
    text: &mut String,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    hint: &str,
    size: Vec2,
    name: Option<&dyn Fn(&str) -> Name>,
) -> Response {
    let t = of(ui);
    // As for a dropdown, there may be less than nothing left for it.
    let (rect, _) = ui.allocate_exact_size(size.max(Vec2::ZERO), Sense::hover());
    let widgets = &ui.visuals().widgets;
    let fill = if ui.is_enabled() && ui.rect_contains_pointer(rect) {
        widgets.hovered.weak_bg_fill
    } else {
        widgets.inactive.weak_bg_fill
    };
    ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
    let inner = rect.shrink2(vec2(field_pad(size.y), 0.0));
    let font = TextStyle::Body.resolve(ui.style());
    let ink = ui.visuals().widgets.inactive.text_color();
    let mut set = |ui: &Ui, text: &dyn egui::TextBuffer, _: f32| {
        let set = name.map_or_else(|| text.as_str().into(), |name| name(text.as_str()));
        ui.fonts_mut(|f| f.layout_job(set.job(&font, ink)))
    };
    let edit = egui::TextEdit::singleline(text);
    let edit = if name.is_some() { edit.layouter(&mut set) } else { edit.password(true) };
    let edit = edit
        .id_salt(id_salt)
        .frame(egui::Frame::NONE)
        .hint_text(RichText::new(hint).color(t.text_placeholder))
        .align(egui::Align2::LEFT_CENTER)
        .min_size(vec2(0.0, size.y))
        .desired_width(inner.width());
    let response = ui.put(inner, edit);
    // What comes next is beside the field, not beside the text in it.
    ui.advance_cursor_after_rect(rect);
    if response.has_focus() {
        focus_ring(ui.painter(), t, rect, false);
    } else {
        underline(ui, rect);
    }
    response
}

/// Carbon's number input, without its label, of `size` whatever it says: a drag value is as wide as
/// its text, and one with a long unit would push away what is beside it. A line under it, or the
/// focus around it while it is written.
pub fn number_field(ui: &mut Ui, size: Vec2, value: egui::DragValue<'_>) -> Response {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    // It begins at the left, as a text does.
    let left = egui::Align::Min;
    let line = egui::Layout::left_to_right(egui::Align::Center).with_main_align(left);
    let mut within = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(line));
    within.shrink_clip_rect(rect);
    within.spacing_mut().button_padding.x = field_pad(size.y);
    let response = within.add(value.clip_text(true).min_size(size));
    if response.has_focus() {
        focus_ring(ui.painter(), of(ui), rect, false);
    } else {
        underline(ui, rect);
    }
    response
}

/// What edits a number, for [`number_field`]: it is written as the user has numbers, and typed with
/// a point or a comma, whatever that is.
pub fn number<N: egui::emath::Numeric>(value: &mut N) -> egui::DragValue<'_> {
    egui::DragValue::new(value)
        .custom_formatter(|x, decimals| {
            i18n::localised(egui::emath::format_with_decimals_in_range(x, decimals))
        })
        .custom_parser(i18n::parse_number)
}

/// A share in percent under its name, `width` wide: Carbon's slider, and beside it the number in a
/// field `height` tall. The slider.
pub fn percent(
    ui: &mut Ui,
    name: &str,
    value: &mut u8,
    range: std::ops::RangeInclusive<u8>,
    [width, height]: [f32; 2],
) -> Response {
    // Room for "100 %".
    let number_w = 48.0 + 2.0 * field_pad(height);
    ui.label(key(ui, name));
    // As tall as the field from the start, or the slider would be in the middle of a lower line.
    let line = egui::Layout::left_to_right(egui::Align::Center);
    ui.allocate_ui_with_layout(vec2(width, height), line, |ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        let slider = slider(ui, value, range.clone(), width - number_w - 16.0, name);
        let number = self::number(value).range(range).suffix(" %");
        number_field(ui, vec2(number_w, height), number.update_while_editing(false));
        slider
    })
    .inner
}

/// Text that helps with what is above it, or below: Carbon's `helper-text-01`.
pub fn helper(ui: &mut Ui, text: impl Into<String>) -> Response {
    ui.label(RichText::new(text).size(LABEL).color(of(ui).text_helper))
}

/// What is not an item in a menu -- a heading, radio buttons, a checkbox -- inset as far as
/// an item's text is, as Carbon's menus have everything.
pub fn in_menu<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let inset = Margin::symmetric(MENU_INSET as i8, 2);
    egui::Frame::new().inner_margin(inset).show(ui, add).inner
}

/// What some of the things in a menu are about, over them.
pub fn menu_heading(ui: &mut Ui, text: &str) {
    in_menu(ui, |ui| ui.label(key(ui, text)));
}

/// Say in the middle of `room` what can be done to have something there, in as many lines as that
/// takes.
pub fn say_in(ui: &Ui, room: Rect, text: &str) {
    let ink = of(ui).text_secondary;
    let wide = (room.width() - 32.0).max(80.0);
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), sans(16.0), ink, wide);
    job.halign = egui::Align::Center;
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let at = room.center() - vec2(0.0, galley.size().y / 2.0);
    ui.painter().galley(at, galley, ink);
}

/// Carbon's selectable tag: a pill that is filled while it is `on`, as one of several filters. The
/// icon is in the ink it has on the ground it is told; `n` is how many things it is of.
pub fn selectable_tag(
    ui: &mut Ui,
    icon: Option<&dyn Fn(Color32) -> (Icon, Color32)>,
    text: &str,
    n: usize,
    on: bool,
) -> Response {
    const HEIGHT: f32 = 24.0;
    const PAD: f32 = TAG_PAD;
    const GAP: f32 = 4.0;
    let (t, enabled) = (of(ui), ui.is_enabled());
    let name = ui.painter().layout_no_wrap(text.to_owned(), sans(LABEL), Color32::PLACEHOLDER);
    let many = ui.painter().layout_no_wrap(n.to_string(), sans(LABEL), Color32::PLACEHOLDER);
    let left = if icon.is_some() { 16.0 + GAP } else { 0.0 };
    let wide = PAD + left + name.size().x + GAP + many.size().x + PAD;
    let (rect, response) = ui.allocate_exact_size(vec2(wide.ceil(), HEIGHT), Sense::click());
    let (ground, ink, second) = match (enabled, on) {
        (true, true) => (t.layer_selected_inverse, t.text_inverse, t.text_inverse),
        (true, false) if response.hovered() => (t.layer_hover_01, t.text_primary, t.text_secondary),
        (true, false) => (t.layer_01, t.text_primary, t.text_secondary),
        (false, true) => (t.layer_selected_01, t.text_disabled, t.text_disabled),
        (false, false) => (t.layer_01, t.text_disabled, t.text_disabled),
    };
    let p = painter(ui);
    paint_tag(&p, rect, ground);
    let round = CornerRadius::same((HEIGHT / 2.0) as u8);
    let edge = match (enabled, on) {
        (true, false) => Some(t.border_inverse),
        (false, false) => Some(t.border_subtle_01),
        (_, true) => None,
    };
    if let Some(edge) = edge {
        p.rect_stroke(rect, round, Stroke::new(1.0, edge), StrokeKind::Inside);
    }
    let mut x = rect.left() + PAD;
    if let Some(icon) = icon {
        let at = Rect::from_center_size(Pos2::new(x + 8.0, rect.center().y), Vec2::splat(16.0));
        let (icon, ink) = icon(ground);
        paint_icon(&p, at, icon, if enabled { ink } else { t.icon_disabled });
        x = at.right() + GAP;
    }
    let wide = name.size().x;
    paint_centred(&p, x, rect.center().y, name, 0.0, ink);
    paint_centred(&p, x + wide + GAP, rect.center().y, many, 0.0, second);
    if response.has_focus() {
        p.rect_stroke(rect, round, Stroke::new(2.0, t.focus), StrokeKind::Inside);
    }
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, on, text));
    response
}

/// Carbon's dismissible tag, of the medium size: what is on it, no wider than `room` lets it be, and a ×
/// that takes it away. Where that is, and whether it was clicked.
pub fn dismissible_tag(
    ui: &mut Ui,
    id: Id,
    look: Tag,
    says: &Name,
    room: f32,
    hints: [&str; 2],
) -> (Rect, bool) {
    const HEIGHT: f32 = 24.0;
    let font = sans(LABEL);
    let fits = says.fitted(ui.ctx(), &font, room - TAG_PAD - 2.0 - HEIGHT);
    let galley = ui.fonts_mut(|f| f.layout_job(fits.job(&font, look.text)));
    let wide = TAG_PAD + galley.size().x + 2.0 + HEIGHT;
    let (rect, response) = ui.allocate_exact_size(vec2(wide.ceil(), HEIGHT), Sense::hover());
    let close = rect.with_min_x(rect.right() - HEIGHT);
    let button = ui.interact(close, id, Sense::click());
    let p = painter(ui);
    paint_tag(&p, rect, look.background);
    if button.hovered() {
        paint_tag(&p, close, look.hover);
    }
    paint_centred(&p, rect.left() + TAG_PAD, rect.center().y, galley, 0.0, look.text);
    let icon = Rect::from_center_size(close.center(), Vec2::splat(16.0));
    paint_icon(&p, icon, Icon::Close, look.text);
    if button.has_focus() {
        let round = CornerRadius::same((HEIGHT / 2.0) as u8);
        p.rect_stroke(close, round, Stroke::new(2.0, of(ui).focus), StrokeKind::Inside);
    }
    response.hint(hints[0]);
    (close, button.hint(hints[1]).clicked())
}

/// A tag's ground: a pill.
pub fn paint_tag(p: &Painter, rect: Rect, fill: Color32) {
    let r = (rect.height() / 2.0).round().clamp(0.0, 255.0) as u8;
    p.rect_filled(rect, CornerRadius::same(r), fill);
}

/// A Carbon accordion item, flush: a row as wide as the panel with a line over it, its title
/// where the text around it starts and a chevron at its right, pointing down while it is
/// closed and up while it is open; below it, when open, what it holds, and a line again.
#[must_use = "show it with .show(ui, …)"]
pub struct Accordion {
    title: String,
    id_salt: Id,
    open: bool,
    shared: bool,
    line: bool,
}

/// How far an accordion's row reaches beyond the text around it, under the pointer.
const ACCORDION_REACH: f32 = 8.0;
/// Its height: Carbon's small.
pub const ACCORDION_ROW: f32 = 32.0;

pub fn accordion(title: impl Into<String>) -> Accordion {
    let title = title.into();
    Accordion { id_salt: Id::unique(&title), title, open: false, shared: false, line: true }
}

impl Accordion {
    pub fn id_salt(mut self, salt: impl std::hash::Hash + std::fmt::Debug) -> Accordion {
        self.id_salt = Id::unique(salt);
        self
    }

    /// One and the same wherever it is drawn: opened for one series it is open for the next.
    pub fn shared(mut self, name: &str) -> Accordion {
        (self.id_salt, self.shared) = (Id::unique(("shared accordion", name)), true);
        self
    }

    /// Without the line above it, where what is above has one.
    pub fn no_line(mut self) -> Accordion {
        self.line = false;
        self
    }

    /// Whether it is open until it is first clicked.
    pub fn default_open(mut self, open: bool) -> Accordion {
        self.open = open;
        self
    }

    /// The row, and what `add` made if it is open.
    pub fn show<R>(self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> (Response, Option<R>) {
        let t = of(ui);
        let id = if self.shared { self.id_salt } else { ui.make_persistent_id(self.id_salt) };
        let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
            ui.ctx(),
            id,
            self.open,
        );
        let rule = Stroke::new(1.0, t.border_subtle_00);
        // Its lines are its own: nothing between it and the item after it.
        let spacing = ui.spacing().item_spacing;
        ui.spacing_mut().item_spacing.y = 0.0;
        let size = vec2(ui.available_width(), ACCORDION_ROW);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        if response.clicked() {
            state.toggle(ui);
        }
        if ui.is_rect_visible(rect) {
            // As far as the panel lets it: where it has no margin, the row ends with it.
            let clip = ui.clip_rect();
            let ground = rect.expand2(vec2(ACCORDION_REACH, 0.0)).intersect(clip);
            let p = ui.painter();
            if response.is_pointer_button_down_on() {
                p.rect_filled(ground, CornerRadius::ZERO, t.layer_active_01);
            } else if response.hovered() {
                p.rect_filled(ground, CornerRadius::ZERO, t.layer_hover_01);
            }
            if self.line {
                p.hline(rect.x_range(), rect.top() + 0.5, rule);
            }
            let room = (rect.width() - 16.0 - 8.0).max(8.0);
            let galley = WidgetText::from(RichText::new(&self.title).font(sans(BODY))).into_galley(
                ui,
                Some(TextWrapMode::Truncate),
                room,
                TextStyle::Body,
            );
            let at = Pos2::new(rect.left(), rect.center().y - galley.size().y / 2.0);
            p.galley(at, galley, t.text_primary);
            let centre = Pos2::new(rect.right() - 8.0, rect.center().y);
            paint_chevron(p, centre, state.openness(ui.ctx()) * PI, t.icon_primary);
            if response.has_focus() {
                focus_ring(p, t, ground, false);
            }
        }
        let open = state.is_open();
        response.widget_info(|| {
            WidgetInfo::selected(Role::DisclosureTriangle, true, open, &self.title)
        });
        let body = state.show_body_unindented(ui, |ui| {
            ui.spacing_mut().item_spacing = spacing;
            ui.add_space(4.0);
            let out = add(ui);
            ui.add_space(12.0);
            out
        });
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().hline(line.x_range(), line.top() + 0.5, rule);
        // The item after it draws its line over this one.
        ui.add_space(-1.0);
        ui.spacing_mut().item_spacing = spacing;
        (response, body.map(|b| b.inner))
    }
}

/// Carbon's modal, `width` wide: a tile in the middle of the window, everything behind it
/// under the overlay and out of reach until it is gone. What is in it -- [`modal_body`],
/// [`modal_buttons`] -- is all of it: it has no bar of its own.
pub fn modal<R>(
    ctx: &Context,
    id: &str,
    width: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> egui::ModalResponse<R> {
    let t = tokens(ctx.global_style().visuals.dark_mode);
    // It has a line around it, right outside of what is in it, and throws no shadow: what is
    // behind it is under the overlay.
    let edge = Stroke::new(1.0, t.border_subtle_01);
    egui::Modal::new(Id::unique(("modal", id)))
        .frame(egui::Frame::new().fill(t.layer_01).stroke(edge).outer_margin(-1))
        .backdrop_color(t.overlay)
        .show(ctx, |ui| {
            ui.set_width(width.max(MODAL_CLOSE));
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            on_layer(ui);
            add(ui)
        })
}

/// What a modal says, under its heading.
pub fn modal_body<R>(ui: &mut Ui, heading: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    modal_close(ui);
    egui::Frame::new()
        .inner_margin(Margin { left: 16, right: 16, top: 16, bottom: 48 })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            modal_heading(ui, heading);
            add(ui)
        })
        .inner
}

/// How large the × of a modal is.
pub const MODAL_CLOSE: f32 = 48.0;

/// The × in the corner of a modal that nothing is in yet: it leaves everything as it is, as Escape
/// does, and [`left`] says so.
pub fn modal_close(ui: &mut Ui) {
    let at = ui.cursor().min + vec2(ui.available_width() - MODAL_CLOSE, 0.0);
    let rect = Rect::from_min_size(at, Vec2::splat(MODAL_CLOSE));
    let id = ui.scope_id().with("close the modal");
    let response = ui.interact(rect, id, Sense::click());
    paint_icon_button(ui, rect, &response, Icon::Close);
    if response.hint(tr!("common-close")).clicked() {
        ui.close();
    }
}

/// What a modal is called, and the gap under that. It is as wide as the × beside it lets it be.
pub fn modal_heading(ui: &mut Ui, heading: &str) {
    ui.scope(|ui| {
        // The × reaches as far into the margin as that is wide.
        ui.set_max_width((ui.available_width() - MODAL_CLOSE + 16.0).max(0.0));
        ui.add(egui::Label::new(RichText::new(heading).font(sans(HEADING))).truncate());
    });
    ui.add_space(16.0 - ui.spacing().item_spacing.y);
}

/// Whether a modal is to be closed with nothing done: by its ×, or by Escape, unless that is for a
/// list that is open in it. A click beside it is none of them, or one that misses would throw away
/// what was picked.
pub fn left<R>(modal: &egui::ModalResponse<R>) -> bool {
    let ctx = &modal.response.ctx;
    let escape = modal.is_top_modal
        && !modal.any_popup_open
        && ctx.input(|i| i.key_pressed(egui::Key::Escape));
    escape || modal.response.should_close()
}

/// The buttons across a modal's foot: the one that leaves things as they are, and the one
/// the modal is there for.
pub fn modal_buttons(ui: &mut Ui, width: f32, leave: &str, go: &str) -> [Response; 2] {
    button_row(ui, width, [(Button::secondary(leave), true), (Button::primary(go), true)])
}

/// Buttons across a modal's foot, as wide as one another, and whether each can be clicked. One
/// that is alone is as wide as one of two, at the right.
pub fn button_row<const N: usize>(
    ui: &mut Ui,
    width: f32,
    buttons: [(Button, bool); N],
) -> [Response; N] {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 1.0;
        let of = N.max(2);
        let each = ((width - (of - 1) as f32) / of as f32).floor();
        let mut room = width;
        if N == 1 {
            ui.add_space(each + 1.0);
            room -= each + 1.0;
        }
        let mut n = 0;
        buttons.map(|(button, enabled)| {
            n += 1;
            // The last takes what is left of a pixel's fraction.
            let wide = if n == N { room } else { each };
            room -= wide + 1.0;
            ui.add_enabled(enabled, button.size(Size::Xl).width(wide))
        })
    })
    .inner
}

/// Fields on a layer -- in a modal -- rather than on the panel's ground: Carbon gives them
/// the next layer's field, or they could not be told from what they are on.
pub fn on_layer(ui: &mut Ui) {
    let t = of(ui);
    let v = ui.visuals_mut();
    for (w, fill) in [
        (&mut v.widgets.inactive, t.field_02),
        (&mut v.widgets.hovered, t.field_hover_02),
        (&mut v.widgets.open, t.field_hover_02),
    ] {
        w.weak_bg_fill = fill;
    }
    v.text_edit_bg_color = Some(t.field_02);
}

/// Whether it is, for [`on_layer`].
fn is_on_layer(ui: &Ui) -> bool {
    let t = of(ui);
    ui.visuals().widgets.inactive.weak_bg_fill == t.field_02 && t.field_02 != t.field_01
}

/// The line under a Carbon field -- a text box, a dropdown, a number -- at `rect`'s bottom. One that
/// is disabled has none.
pub fn underline(ui: &Ui, rect: Rect) {
    if ui.is_enabled() {
        let stroke = Stroke::new(1.0, of(ui).border_strong_01);
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, stroke);
    }
}

/// The inset of what is written in a field so many points tall.
fn field_pad(height: f32) -> f32 {
    if height < 32.0 {
        8.0
    } else {
        16.0
    }
}

/// How bad what a notification says is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Info,
    Success,
}

impl Severity {
    /// Its colour, its icon, and the colour of what the icon leaves open.
    pub fn look(self, t: &Tokens) -> (Color32, Icon, Color32) {
        match self {
            Severity::Error => (t.support_error, Icon::ErrorFilled, t.icon_inverse),
            Severity::Warning => (t.support_warning, Icon::WarningAltFilled, Color32::BLACK),
            Severity::Info => (t.support_info, Icon::InformationFilled, t.icon_inverse),
            Severity::Success => (t.support_success, Icon::CheckmarkFilled, t.icon_inverse),
        }
    }
}

/// Carbon's inline notification, compact: a ground of its kind, a bar of its colour at the
/// left, its icon, and `add`'s content.
pub fn notification<R>(ui: &mut Ui, severity: Severity, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = of(ui);
    let ground = match severity {
        Severity::Error => t.notification_error,
        Severity::Warning => t.notification_warning,
        Severity::Info => t.notification_info,
        Severity::Success => t.notification_success,
    };
    let (colour, icon, inner) = severity.look(t);
    // Compact: a 16 px icon, 8 px around what it says.
    let frame = egui::Frame::new().fill(ground).inner_margin(Margin {
        left: 3 + 8 + 16 + 8,
        right: 8,
        top: 8,
        bottom: 8,
    });
    let shown = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    });
    let r = shown.response.rect;
    ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(3.0, r.height())), 0.0, colour);
    let icon_rect = Rect::from_min_size(r.min + vec2(3.0 + 8.0, 9.0), Vec2::splat(16.0));
    paint_filled(ui.painter(), icon_rect, icon, colour, inner);
    shown.inner
}

/// Carbon's toast notification: [`notification`] on a card of its own, with a line around it and a
/// shadow under it. None is for what is not done yet, which has a spinner instead of an icon.
pub fn toast<R>(
    ui: &mut Ui,
    severity: Option<Severity>,
    add: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    let t = of(ui);
    let (colour, ..) = severity.unwrap_or(Severity::Info).look(t);
    // What throws it is under what is on the card, and as large, which is known only after it.
    let under = ui.painter().add(Shape::Noop);
    let shown = ui.scope(|ui| match severity {
        Some(severity) => notification(ui, severity, add),
        None => {
            let frame = egui::Frame::new().fill(t.notification_info);
            let frame = frame.inner_margin(Margin { left: 35, right: 8, top: 8, bottom: 8 });
            let shown = frame.show(ui, |ui| {
                ui.set_width(ui.available_width());
                add(ui)
            });
            let r = shown.response.rect;
            let bar = Rect::from_min_size(r.min, vec2(3.0, r.height()));
            ui.painter().rect_filled(bar, 0.0, colour);
            let ring = Rect::from_min_size(r.min + vec2(11.0, 10.0), Vec2::splat(16.0));
            spinner(ui, 16.0).paint_at(ui, ring);
            shown.inner
        }
    });
    let rect = shown.response.rect;
    let shadow = ui.visuals().popup_shadow.as_shape(rect, CornerRadius::ZERO);
    ui.painter().set(under, shadow);
    let line = Stroke::new(1.0, colour.gamma_multiply(0.4));
    ui.painter().rect_stroke(rect, 0.0, line, StrokeKind::Inside);
    shown
}

/// Carbon's loading indicator: a part of a ring that goes around on all of it.
#[must_use = "add it with ui.add(…), or paint it with .paint_at(…)"]
pub struct Spinner {
    size: f32,
}

pub fn spinner(_ui: &Ui, size: f32) -> Spinner {
    Spinner { size }
}

impl Spinner {
    /// In the middle of `rect`, as large as that lets it be.
    pub fn paint_at(&self, ui: &Ui, rect: Rect) {
        /// How long it goes around once, in seconds.
        const TURN: f64 = 0.69;
        if !ui.is_rect_visible(rect) {
            return;
        }
        ui.ctx().request_repaint();
        let t = of(ui);
        let across = rect.size().min_elem();
        // The small one is thicker, and less of it goes around.
        let (thick, part) = if across <= 16.0 { (0.16, 0.48) } else { (0.10, 0.81) };
        let stroke = |ink| Stroke::new(across * thick, ink);
        let radius = across * (1.0 - thick) / 2.0;
        let p = ui.painter();
        p.circle_stroke(rect.center(), radius, stroke(t.layer_accent_01));
        let from = (ui.input(|i| i.time) / TURN).fract() as f32 * 2.0 * PI;
        const STEPS: usize = 32;
        let at = |i: usize| {
            let angle = from + part * 2.0 * PI * i as f32 / STEPS as f32;
            rect.center() + radius * Vec2::angled(angle)
        };
        p.line((0..=STEPS).map(at).collect(), stroke(t.interactive));
    }
}

impl Widget for Spinner {
    fn ui(self, ui: &mut Ui) -> Response {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(self.size), Sense::hover());
        response.widget_info(|| WidgetInfo::new(Role::ProgressIndicator));
        self.paint_at(ui, rect);
        response
    }
}

// --- the header ----------------------------------------------------------------------------

/// The product's name at the header's left, a line after it, and room before what follows:
/// an item's ground under the pointer stays clear of the line.
pub fn header_name(ui: &mut Ui, name: &str) {
    let galley = ui.painter().layout_no_wrap(name.to_owned(), semibold(BODY), header::TEXT_HOVER);
    let (before, after) = (16.0, 8.0);
    let size = vec2(16.0 + galley.size().x + before + 1.0 + after, header::HEIGHT);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let at = Pos2::new(rect.left() + 16.0, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, header::TEXT_HOVER);
    let x = rect.right() - after - 0.5;
    let half = 8.0;
    ui.painter().vline(
        x,
        (rect.center().y - half)..=(rect.center().y + half),
        Stroke::new(1.0, header::RULE_STRONG),
    );
}

/// An item of the header: its text, and a chevron if it opens a menu -- give that menu
/// [`egui::Popup::menu`] of the response; the item shows it open while it is.
pub fn header_item(ui: &mut Ui, text: &str, menu: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), sans(BODY), Color32::PLACEHOLDER);
    let pad = 12.0;
    let chevron = if menu { 8.0 + 12.0 } else { 0.0 };
    let size = vec2(pad + galley.size().x + chevron + pad, header::HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let open =
        menu && egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
    let hot = response.hovered() || open;
    let fill = if open {
        header::OPEN
    } else if response.is_pointer_button_down_on() {
        header::ACTIVE
    } else if response.hovered() {
        header::HOVER
    } else {
        header::BACKGROUND
    };
    let ink = if hot { header::TEXT_HOVER } else { header::TEXT };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::ZERO, fill);
    let at = Pos2::new(rect.left() + pad, rect.center().y - galley.size().y / 2.0);
    p.galley(at, galley, ink);
    if menu {
        let centre = Pos2::new(rect.right() - pad - 6.0, rect.center().y);
        paint_chevron(p, centre, if open { PI } else { 0.0 }, ink);
    }
    if open {
        p.rect_filled(
            Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - 2.0), rect.max),
            CornerRadius::ZERO,
            header::ACCENT,
        );
    }
    if response.has_focus() {
        p.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(2.0, header::FOCUS),
            StrokeKind::Inside,
        );
    }
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    response
}

/// How wide a tab of the header is, without its name or with it.
pub fn header_tab_width(ui: &Ui, name: Option<&str>) -> f32 {
    let font = semibold(BODY);
    let name = name.map(|n| ui.painter().layout_no_wrap(n.to_owned(), font, Color32::WHITE));
    (2.0 * TOOL_PAD + 16.0 + name.map_or(0.0, |g| TOOL_GAP + g.size().x)).ceil()
}

/// A tab of the header at `rect`: its icon in the tab's colour and, if it has the room, its name.
/// The one that is open has a line under it.
pub fn header_tab(
    ui: &mut Ui,
    rect: Rect,
    icon: Icon,
    colour: Color32,
    (name, named): (&str, bool),
    open: bool,
) -> Response {
    let id = Id::unique(("header tab", name));
    let response = header_part(ui, rect, id, (icon, Some(colour)), (name, named), open);
    response.widget_info(|| WidgetInfo::selected(Role::Tab, true, open, name));
    response
}

/// What opens a panel under the header, and closes it, as wide as a tab ([`header_tab_width`]) and
/// at `rect`. It is `open` as a menu of the header is: on a lighter ground, with a line under it.
/// `dot` is what goes on in the panel, which is on its icon.
pub fn header_toggle(
    ui: &mut Ui,
    rect: Rect,
    icon: Icon,
    (name, named): (&str, bool),
    open: bool,
    dot: Option<Color32>,
) -> Response {
    let id = Id::unique(("header toggle", name));
    let response = header_part(ui, rect, id, (icon, None), (name, named), open);
    if let Some(ink) = dot {
        let at = Pos2::new(rect.left() + TOOL_PAD + 15.0, rect.center().y - 6.0);
        ui.painter().circle_filled(at, 4.5, header_ground(&response, open));
        ui.painter().circle_filled(at, 3.5, ink);
    }
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, open, name));
    response
}

/// The ground of a part of the header.
fn header_ground(response: &Response, open: bool) -> Color32 {
    if response.is_pointer_button_down_on() {
        header::ACTIVE
    } else if response.hovered() {
        header::HOVER
    } else if open {
        header::OPEN
    } else {
        header::BACKGROUND
    }
}

/// A part of the header with an icon, in a colour of its own or in that of the text, and a name.
fn header_part(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    (icon, colour): (Icon, Option<Color32>),
    (name, named): (&str, bool),
    open: bool,
) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::ZERO, header_ground(&response, open));
    let ink = if open || response.hovered() { header::TEXT_HOVER } else { header::TEXT };
    let at = Pos2::new(rect.left() + TOOL_PAD + 8.0, rect.center().y);
    let icon_ink = colour.unwrap_or(ink);
    paint_icon(p, Rect::from_center_size(at, Vec2::splat(16.0)), icon, icon_ink);
    if named {
        let font = if open { semibold(BODY) } else { sans(BODY) };
        let galley = p.layout_no_wrap(name.to_owned(), font, ink);
        let x = rect.left() + TOOL_PAD + 16.0 + TOOL_GAP;
        p.galley(Pos2::new(x, rect.center().y - galley.size().y / 2.0), galley, ink);
    }
    if open {
        let line = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - 2.0), rect.max);
        p.rect_filled(line, CornerRadius::ZERO, colour.unwrap_or(header::ACCENT));
    }
    if response.has_focus() {
        let line = Stroke::new(2.0, header::FOCUS);
        p.rect_stroke(rect, CornerRadius::ZERO, line, StrokeKind::Inside);
    }
    response
}

/// One of the window's own buttons at the header's right: an icon in a square a little wider
/// than the header is tall, `danger` -- the one that closes -- on red under the pointer.
pub fn window_button(ui: &mut Ui, icon: Icon, label: &str, danger: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(44.0, header::HEIGHT), Sense::click());
    let p = ui.painter();
    let (down, hot) = (response.is_pointer_button_down_on(), response.hovered());
    let ground = match (danger, down, hot) {
        (true, true, _) => header::DANGER_ACTIVE,
        (true, false, true) => header::DANGER,
        (false, true, _) => header::ACTIVE,
        (false, false, true) => header::HOVER,
        _ => Color32::TRANSPARENT,
    };
    p.rect_filled(rect, CornerRadius::ZERO, ground);
    let ink = if hot || down { Color32::WHITE } else { header::TEXT };
    paint_icon(p, Rect::from_center_size(rect.center(), Vec2::splat(16.0)), icon, ink);
    if response.has_focus() {
        p.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(2.0, header::FOCUS),
            StrokeKind::Inside,
        );
    }
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    response
}

/// `text` in Plex Mono where it is numbers and in Plex Sans elsewhere: `12.5 s`,
/// `3 files · 2 plotted`, `-2.5e-3`.
pub fn numbers_in(text: &str, size: f32, colour: Color32) -> egui::text::LayoutJob {
    let chars: Vec<char> = text.chars().collect();
    let digit = |k: usize| chars.get(k).is_some_and(char::is_ascii_digit);
    let numeric = |i: usize| match chars[i] {
        '0'..='9' => true,
        // Between digits: a decimal point, a thousands separator.
        '.' | ',' => i > 0 && digit(i - 1) && digit(i + 1),
        // An exponent: after a digit, before one or a signed one.
        'e' | 'E' => {
            i > 0
                && digit(i - 1)
                && (digit(i + 1) || matches!(chars.get(i + 1), Some('-' | '+')) && digit(i + 2))
        }
        // A sign: before a digit, not inside a word, unless after an exponent.
        '-' | '+' | '\u{2212}' => {
            digit(i + 1)
                && (i == 0
                    || !chars[i - 1].is_alphanumeric()
                    || matches!(chars[i - 1], 'e' | 'E') && i >= 2 && digit(i - 2))
        }
        _ => false,
    };
    let mut job = egui::text::LayoutJob::default();
    let mut push = |part: &str, number: bool| {
        let font = if number { mono(size) } else { sans(size) };
        job.append(part, 0.0, egui::TextFormat::simple(font, colour));
    };
    let (mut start, mut byte, mut run) = (0, 0, None);
    for (i, c) in chars.iter().enumerate() {
        let n = numeric(i);
        if let Some(m) = run.filter(|&m| m != n) {
            push(&text[start..byte], m);
            start = byte;
        }
        run = Some(n);
        byte += c.len_utf8();
    }
    if let Some(m) = run {
        push(&text[start..], m);
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_font_has_a_face_of_its_own_and_its_italics_another() {
        let first = |font: &FontId| {
            let faces = faces(&font.family);
            (**faces.first().expect("a face")).as_ref().as_ptr()
        };
        let fonts = [sans(BODY), semibold(BODY), condensed(BODY)];
        let all: Vec<_> = fonts.iter().flat_map(|f| [first(f), first(&italic(f))]).collect();
        for (i, face) in all.iter().enumerate() {
            assert!(!all[..i].contains(face), "font {i} is one of those before it");
        }
    }

    #[test]
    fn every_icon_rasterises() {
        let all = [
            Icon::Add,
            Icon::AiGenerate,
            Icon::AiLaunch,
            Icon::AiLabel,
            Icon::ArrowUp,
            Icon::Book,
            Icon::ChevronRight,
            Icon::Code,
            Icon::Folder,
            Icon::Image,
            Icon::Information,
            Icon::Recent,
            Icon::Save,
            Icon::Send,
            Icon::SendFilled,
            Icon::Stop,
            Icon::TrashCan,
            Icon::Copy,
            Icon::Undo,
            Icon::ArrowsHorizontal,
            Icon::CaretDown,
            Icon::CaretRight,
            Icon::ChartHistogram,
            Icon::ChartLine,
            Icon::Checkmark,
            Icon::CheckmarkFilled,
            Icon::ChevronDown,
            Icon::Close,
            Icon::CollapseAll,
            Icon::Draggable,
            Icon::Edit,
            Icon::Email,
            Icon::ErrorFilled,
            Icon::Export,
            Icon::FitToScreen,
            Icon::Flag,
            Icon::FolderOpen,
            Icon::FunctionMath,
            Icon::HorizontalView,
            Icon::InformationFilled,
            Icon::Launch,
            Icon::Link,
            Icon::LineVertical,
            Icon::LineHorizontal,
            Icon::LineRising,
            Icon::LineFalling,
            Icon::Map,
            Icon::Maximize,
            Icon::Meter,
            Icon::Pointer,
            Icon::Popup,
            Icon::Reset,
            Icon::RightPanelClose,
            Icon::RightPanelOpen,
            Icon::RotateFit,
            Icon::Search,
            Icon::Activity,
            Icon::Document,
            Icon::ExpandAll,
            Icon::List,
            Icon::Ruler,
            Icon::SettingsAdjust,
            Icon::Settings,
            Icon::Square,
            Icon::Subtract,
            Icon::WarningAltFilled,
        ];
        for icon in all {
            let image = rasterise(icon.svg(), 16).expect("an icon");
            let ink = image.pixels().iter().filter(|p| p.a() > 0).count();
            assert!(ink > 8 && ink < 256, "{icon:?}: {ink} pixels inked");
            if let Some(inner) = icon.inner() {
                assert!(rasterise(inner, 16).is_some_and(|i| i.pixels().iter().any(|p| p.a() > 0)));
            }
        }
    }

    /// The caret is where the text is, and both are in the middle of the field: in one that says
    /// only its hint, in one with an alias, and in one whose text is longer than it is.
    #[test]
    fn the_caret_and_the_text_are_in_the_middle_of_a_field() {
        type Field = fn(&mut Ui, &mut String) -> Response;
        let fields: [(&str, f32, Field); 4] = [
            ("text", 40.0, |ui, s| text_field(ui, s, "a", "None", vec2(200.0, 40.0))),
            ("alias", 40.0, |ui, s| {
                name_field(ui, s, "b", "None", vec2(200.0, 40.0), |a| Name::alias(a))
            }),
            ("small alias", 24.0, |ui, s| {
                name_field(ui, s, "c", "None", vec2(200.0, 24.0), |a| Name::alias(a))
            }),
            ("search", 32.0, |ui, s| search(ui, s, "d", "None", 32.0)),
        ];
        for (name, height, field) in fields {
            for text in ["", "speed", "The speed over ground as the receiver has it"] {
                let ctx = Context::default();
                install(&ctx);
                let mut text = text.to_owned();
                let mut middle = 0.0;
                let mut out = None;
                for _ in 0..3 {
                    let one = ctx.run_ui(egui::RawInput::default(), |ui| {
                        let response = field(ui, &mut text);
                        middle = response.rect.center().y;
                        assert_eq!(response.rect.height(), height);
                        response.request_focus();
                    });
                    out = Some((one.platform_output.ime, one.shapes.clone()));
                    one.drop_without_applying_deltas();
                }
                let (ime, shapes) = out.unwrap();
                let caret = ime.expect("the field has the focus").cursor_rect;
                let off = caret.center().y - middle;
                assert!(off.abs() <= 1.0, "{name}, {text:?}: the caret is off by {off}");
                assert!(caret.height() > 10.0, "{name}, {text:?}: {caret:?}");
                let said = shapes.iter().filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) if !t.galley.text().is_empty() => {
                        Some(t.visual_bounding_rect())
                    }
                    _ => None,
                });
                for said in said {
                    // Its letters hang a little below or above the middle of their line.
                    let off = said.center().y - middle;
                    assert!(off.abs() <= 4.0, "{name}, {text:?}: the text is off by {off}");
                }
            }
        }
    }

    #[test]
    fn a_modal_is_left_by_its_cross_or_by_escape_and_not_by_a_click_beside_it() {
        let ctx = Context::default();
        install(&ctx);
        let window = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        // Whether it is left in a frame with these events, where it is, and where its button.
        let frame = |events: Vec<egui::Event>| {
            let input =
                egui::RawInput { screen_rect: Some(window), events, ..egui::RawInput::default() };
            let mut seen = None;
            let out = ctx.run_ui(input, |ui| {
                let shown = modal(ui.ctx(), "test", 400.0, |ui| {
                    modal_body(ui, "A heading that is longer than there is room for", |ui| {
                        ui.label("What it says");
                    });
                    let [close] = button_row(ui, 400.0, [(Button::primary("Close"), true)]);
                    close.rect
                });
                seen = Some((left(&shown), shown.response.rect, shown.inner));
            });
            out.drop_without_applying_deltas();
            seen.unwrap()
        };
        let click = |at: Pos2| {
            frame(vec![egui::Event::PointerMoved(at)]);
            [true, false].map(|pressed| {
                let button = egui::PointerButton::Primary;
                let modifiers = egui::Modifiers::NONE;
                frame(vec![egui::Event::PointerButton { pos: at, button, pressed, modifiers }]).0
            })
        };
        for _ in 0..3 {
            assert!(!frame(vec![]).0);
        }
        let (_, rect, close) = frame(vec![]);
        assert_eq!(rect.width(), 400.0);
        // The button is in the right half, up to the edge.
        assert_eq!((close.right(), close.bottom()), (rect.right(), rect.bottom()));
        assert!((close.width() - 200.0).abs() <= 1.0, "{close:?}");
        assert_eq!(click(rect.min - vec2(40.0, 40.0)), [false, false]);
        assert_eq!(click(rect.center()), [false, false]);
        assert_eq!(click(rect.right_top() + vec2(-20.0, 20.0)), [false, true]);
        let key = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        assert!(frame(vec![key]).0);
    }

    #[test]
    fn post_processing_can_be_read_on_every_row() {
        for t in [&WHITE, &G100] {
            let grounds = [
                t.background,
                t.layer_01,
                t.layer_hover_01,
                t.layer_selected_01,
                t.layer_selected_hover_01,
            ];
            for ground in grounds {
                let kpi = match ground == t.layer_selected_hover_01 {
                    true => t.post_kpi_selected,
                    false => t.post_kpi,
                };
                for ink in [t.post_series, t.post_analysis, t.post_highlight, kpi] {
                    let c = contrast(ink, ground);
                    assert!(c >= 4.5, "{ink:?} on {ground:?}: {c:.2}");
                }
            }
        }
        // The grade next to each cannot.
        for next in [0x0f62fe, 0xd02670, 0x007d79] {
            assert!(contrast(hex(next), WHITE.layer_selected_hover_01) < 4.5);
        }
        for next in [0x78a9ff, 0xff7eb6, 0x08bdba] {
            assert!(contrast(hex(next), G100.layer_selected_hover_01) < 4.5);
        }
    }

    #[test]
    fn every_highlight_is_seen_on_either_ground_and_told_from_the_next() {
        // What those see who do not see red, and those who do not see green (Machado et al., 2009).
        const PROTAN: [[f32; 3]; 3] = [
            [0.152286, 1.052583, -0.204868],
            [0.114503, 0.786281, 0.099216],
            [-0.003882, -0.048116, 1.051998],
        ];
        const DEUTAN: [[f32; 3]; 3] = [
            [0.367322, 0.860646, -0.227968],
            [0.280085, 0.672501, 0.047413],
            [-0.01182, 0.04294, 0.968881],
        ];
        let seen = |c: Color32, by: [[f32; 3]; 3]| {
            let [r, g, b, _] = egui::Rgba::from(c).to_array();
            let [r, g, b] = by.map(|of| (of[0] * r + of[1] * g + of[2] * b).clamp(0.0, 1.0));
            Color32::from(egui::Rgba::from_rgb(r, g, b))
        };
        for (t, marks) in [&WHITE, &G100].into_iter().zip(HIGHLIGHTS) {
            for (i, mark) in marks.iter().enumerate() {
                let c = contrast(mark.ink, t.background);
                // The first ones are all about as strong.
                let strong = if i < 7 { 4.5..=11.0 } else { 3.0..=14.0 };
                assert!(strong.contains(&c), "{mark:?}: {c:.2}");
                assert!(contrast(mark.tag_ink, mark.tag) >= 4.5, "{mark:?}");
                // What is left of it in a region.
                let region = t.background.lerp_to_gamma(mark.ink, 0.14);
                let least = if i < 7 { 6.0 } else { 4.5 };
                assert!(apart(region, t.background) >= least, "{mark:?}");
                for other in &marks[..i] {
                    assert!(apart(mark.ink, other.ink) >= 9.0, "{mark:?} and {other:?}");
                }
                let next = marks[(i + 1) % marks.len()];
                for by in [PROTAN, DEUTAN] {
                    let far = apart(seen(mark.ink, by), seen(next.ink, by));
                    assert!(far >= 10.0, "{mark:?} and {next:?}: {far:.1}");
                }
            }
            assert_eq!(marks[0].ink, t.post_highlight, "the first is as their names are");
            // Each is one of a family of two, and their names say how these are to one another.
            let mut paired: Vec<usize> = highlight_families().into_iter().flatten().collect();
            paired.sort_unstable();
            assert!(paired.into_iter().eq(0..MARKS));
            let light = |i: usize| contrast(marks[i].ink, Color32::BLACK);
            for (i, name) in HIGHLIGHT_NAMES.iter().enumerate() {
                let Some((tone, family)) = name.split_once(' ') else { continue };
                let plain = HIGHLIGHT_NAMES.iter().position(|n| *n == family).expect(name);
                assert!((tone == "Light") == (light(i) > light(plain)), "{name}");
            }
            // The colours of the plots are not as even.
            let plots = CATEGORICAL[usize::from(t.dark)].map(|c| contrast(c, t.background));
            assert!(plots.iter().any(|c| *c < 4.5) && plots.iter().any(|c| *c > 11.0));
            // Whatever somebody picks, its label can be read.
            for own in [0x000000, 0xffffff, 0xff0000, 0x00ff00, 0x0000ff, 0xffff00, 0x808080] {
                let mark = Mark::custom(hex(own), t.dark);
                assert!(contrast(mark.tag_ink, mark.tag) >= 4.5, "{mark:?}");
            }
        }
    }

    #[test]
    fn the_handle_of_a_scroll_bar_is_seen_on_its_track() {
        for t in [&WHITE, &G100] {
            let mut s = Style::default();
            style(&mut s, t);
            // At rest and held: the wheel scrolls with the pointer nowhere near the bar.
            for handle in [s.visuals.widgets.inactive.bg_fill, s.visuals.widgets.active.bg_fill] {
                let c = contrast(handle, s.visuals.extreme_bg_color);
                assert!(c >= 2.8, "{handle:?}: {c:.2}");
            }
            assert_eq!(s.visuals.widgets.inactive.weak_bg_fill, t.field_01, "a field's is its own");
        }
    }

    #[test]
    fn premultiplied_tokens_are_what_carbon_says() {
        // rgba(141, 141, 141, 0.12) over white: 141 * 0.12 + 255 * 0.88 = 241.3.
        let c = WHITE.background_hover;
        let over_white = u32::from(c.r()) + 255 - u32::from(c.a());
        assert!(over_white.abs_diff(241) <= 1, "{c:?}");
        assert_eq!(c.a(), 31);
    }

    #[test]
    fn numbers_are_set_apart_from_words() {
        let job = numbers_in("3 files · 1.5 MiB, from -2.5e-3 s", 12.0, Color32::WHITE);
        let parts: Vec<(&str, bool)> = job
            .sections
            .iter()
            .map(|s| {
                let text = &job.text[s.byte_range.start.0..s.byte_range.end.0];
                (text, s.format.font_id.family == mono(12.0).family)
            })
            .collect();
        assert_eq!(
            parts,
            vec![
                ("3", true),
                (" files · ", false),
                ("1.5", true),
                (" MiB, from ", false),
                ("-2.5e-3", true),
                (" s", false)
            ]
        );
    }
}
