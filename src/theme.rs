use crate::fonts::Font;
use egui::Color32;
use std::sync::atomic::{AtomicUsize, Ordering};

/// How the tab strip is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tabs {
    /// The original coloured blocks.
    Classic,
    /// Floating rounded pills (no theme uses these now).
    #[allow(dead_code)]
    Pill,
    /// Flat full-height tabs with a line along the top of the active one.
    Square,
    /// Tabs with rounded top corners that merge into the content below.
    Rounded,
    /// Bare labels; the active one is underlined.
    Underline,
}

pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub blurb: &'static str,
    /// The redesigned layout: pane title bars, roomier spacing, proportional type for window furniture.
    pub glow: bool,
    /// 0..1: how much coloured light (halos, tinted fills, backdrop) the theme uses. 0 is flat and quiet.
    pub halo: f32,
    pub bg: Color32,
    pub bg2: Color32,
    pub pane_bg: Color32,
    pub titlebar: Color32,
    pub border: Color32,
    pub focus: Color32,
    pub glow2: Color32,
    pub accent: Color32,
    pub dim: Color32,
    pub green: Color32,
    pub red: Color32,
    pub bash: Color32,
    pub selection: Color32,
    pub hover: Color32,
    pub key: Color32,
    pub info: Color32,
    pub attention: Color32,
    /// Body text.
    pub text: Color32,
    pub radius: u8,
    pub gap: f32,
    /// Space between a pane's edge and its content.
    pub pad: f32,
    /// Height of the pane title bar; 0 for none.
    pub header: f32,
    /// Space around the whole grid.
    pub margin: f32,
    /// Height of the tab strip.
    pub tabs_h: f32,
    /// The monospace face for transcripts and input.
    pub font: Font,
    pub tabs: Tabs,
    /// Corners of buttons, chips and menus items.
    pub widget_radius: u8,
    /// Corners of dialogs and menus.
    pub window_radius: u8,
    /// Corners of the message box.
    pub input_radius: u8,
    /// Soft drop shadow under each pane.
    pub shadow: bool,
    /// Added to dark neutrals, fading out towards white, so greys pick up the theme's hue.
    tint: [i16; 3],
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub static THEMES: [Theme; 16] = [
    Theme {
        id: "classic",
        name: "Classic",
        blurb: "The original terminal-black look",
        glow: false,
        halo: 0.0,
        bg: rgb(0x0c, 0x0c, 0x0c),
        bg2: rgb(0x0c, 0x0c, 0x0c),
        pane_bg: rgb(0x0c, 0x0c, 0x0c),
        titlebar: rgb(0x1c, 0x1c, 0x1c),
        border: rgb(0x2a, 0x2a, 0x2a),
        focus: rgb(0x3b, 0x78, 0xff),
        glow2: rgb(0x3b, 0x78, 0xff),
        accent: rgb(0xd9, 0x77, 0x57),
        dim: rgb(0x8a, 0x8a, 0x8a),
        green: rgb(0x4e, 0xba, 0x65),
        red: rgb(0xe0, 0x5a, 0x5a),
        bash: rgb(0xfd, 0x5d, 0xb1),
        selection: rgb(0x26, 0x3a, 0x5c),
        hover: rgb(0x17, 0x1b, 0x22),
        key: rgb(0xb1, 0xb9, 0xf9),
        info: rgb(0x8f, 0xb8, 0xff),
        attention: rgb(0xff, 0xb8, 0x3d),
        text: rgb(0xcc, 0xcc, 0xcc),
        radius: 4,
        gap: 4.0,
        pad: 6.0,
        header: 0.0,
        margin: 4.0,
        tabs_h: 30.0,
        font: Font::Cascadia,
        tabs: Tabs::Classic,
        widget_radius: 2,
        window_radius: 6,
        input_radius: 4,
        shadow: false,
        tint: [0, 0, 0],
    },
    Theme {
        id: "graphite",
        name: "Graphite",
        blurb: "Neutral, quiet, hairline borders",
        glow: true,
        halo: 0.0,
        bg: rgb(0x0d, 0x0d, 0x0f),
        bg2: rgb(0x0d, 0x0d, 0x0f),
        pane_bg: rgb(0x15, 0x15, 0x17),
        titlebar: rgb(0x0d, 0x0d, 0x0f),
        border: rgb(0x26, 0x26, 0x2b),
        focus: rgb(0x74, 0x74, 0x7f),
        glow2: rgb(0xd9, 0x77, 0x57),
        accent: rgb(0xd9, 0x77, 0x57),
        dim: rgb(0x86, 0x86, 0x8f),
        green: rgb(0x5b, 0xb9, 0x7a),
        red: rgb(0xe0, 0x62, 0x62),
        bash: rgb(0xf0, 0x7a, 0xb8),
        selection: rgb(0x25, 0x25, 0x2c),
        hover: rgb(0x1a, 0x1a, 0x1e),
        key: rgb(0xa9, 0xb4, 0xf5),
        info: rgb(0x8f, 0xb8, 0xff),
        attention: rgb(0xe8, 0xb0, 0x4a),
        text: rgb(0xcc, 0xcc, 0xcc),
        radius: 10,
        gap: 4.0,
        pad: 16.0,
        header: 36.0,
        margin: 4.0,
        tabs_h: 34.0,
        font: Font::Cascadia,
        tabs: Tabs::Rounded,
        widget_radius: 8,
        window_radius: 16,
        input_radius: 12,
        shadow: true,
        tint: [0, 0, 3],
    },
    Theme {
        id: "midnight",
        name: "Midnight",
        blurb: "Graphite with a cool blue cast",
        glow: true,
        halo: 0.0,
        bg: rgb(0x0a, 0x0c, 0x11),
        bg2: rgb(0x0a, 0x0c, 0x11),
        pane_bg: rgb(0x10, 0x13, 0x1a),
        titlebar: rgb(0x0a, 0x0c, 0x11),
        border: rgb(0x22, 0x28, 0x36),
        focus: rgb(0x5b, 0x8d, 0xef),
        glow2: rgb(0x5b, 0x8d, 0xef),
        accent: rgb(0xe0, 0x87, 0x6a),
        dim: rgb(0x7f, 0x89, 0x9b),
        green: rgb(0x5b, 0xb9, 0x7a),
        red: rgb(0xe0, 0x62, 0x62),
        bash: rgb(0xf0, 0x7a, 0xb8),
        selection: rgb(0x1b, 0x2a, 0x45),
        hover: rgb(0x14, 0x18, 0x22),
        key: rgb(0xa9, 0xc4, 0xff),
        info: rgb(0x8f, 0xb8, 0xff),
        attention: rgb(0xe8, 0xb0, 0x4a),
        text: rgb(0xcc, 0xcc, 0xcc),
        radius: 10,
        gap: 4.0,
        pad: 16.0,
        header: 36.0,
        margin: 4.0,
        tabs_h: 34.0,
        font: Font::Cascadia,
        tabs: Tabs::Rounded,
        widget_radius: 8,
        window_radius: 16,
        input_radius: 12,
        shadow: true,
        tint: [-1, 1, 8],
    },
    Theme {
        id: "studio",
        name: "Studio Code",
        blurb: "Inspired by VS Code Dark Modern",
        glow: true,
        halo: 0.0,
        bg: rgb(0x18, 0x18, 0x18),
        bg2: rgb(0x18, 0x18, 0x18),
        pane_bg: rgb(0x1f, 0x1f, 0x1f),
        titlebar: rgb(0x18, 0x18, 0x18),
        border: rgb(0x2b, 0x2b, 0x2b),
        focus: rgb(0x00, 0x78, 0xd4),
        glow2: rgb(0x00, 0x78, 0xd4),
        accent: rgb(0xce, 0x91, 0x78),
        dim: rgb(0x9d, 0x9d, 0x9d),
        green: rgb(0x6a, 0x99, 0x55),
        red: rgb(0xf1, 0x4c, 0x4c),
        bash: rgb(0xc5, 0x86, 0xc0),
        selection: rgb(0x26, 0x4f, 0x78),
        hover: rgb(0x2a, 0x2d, 0x2e),
        key: rgb(0x9c, 0xdc, 0xfe),
        info: rgb(0x56, 0x9c, 0xd6),
        attention: rgb(0xdc, 0xdc, 0xaa),
        text: rgb(0xcc, 0xcc, 0xcc),
        radius: 0,
        gap: 2.0,
        pad: 14.0,
        header: 35.0,
        margin: 0.0,
        tabs_h: 35.0,
        font: Font::Consolas,
        tabs: Tabs::Square,
        widget_radius: 2,
        window_radius: 6,
        input_radius: 2,
        shadow: false,
        tint: [21, 21, 21],
    },
    Theme {
        id: "redmond",
        name: "Redmond Terminal",
        blurb: "Inspired by Windows Terminal (Campbell)",
        glow: true,
        halo: 0.0,
        bg: rgb(0x0c, 0x0c, 0x0c),
        bg2: rgb(0x0c, 0x0c, 0x0c),
        pane_bg: rgb(0x0c, 0x0c, 0x0c),
        titlebar: rgb(0x20, 0x20, 0x20),
        border: rgb(0x2b, 0x2b, 0x2b),
        focus: rgb(0x3b, 0x78, 0xff),
        glow2: rgb(0x3b, 0x78, 0xff),
        accent: rgb(0xc1, 0x9c, 0x00),
        dim: rgb(0x76, 0x76, 0x76),
        green: rgb(0x16, 0xc6, 0x0c),
        red: rgb(0xe7, 0x48, 0x56),
        bash: rgb(0xb4, 0x00, 0x9e),
        selection: rgb(0x1b, 0x2f, 0x5e),
        hover: rgb(0x1a, 0x1a, 0x1a),
        key: rgb(0x61, 0xd6, 0xd6),
        info: rgb(0x3a, 0x96, 0xdd),
        attention: rgb(0xf9, 0xf1, 0xa5),
        text: rgb(0xcc, 0xcc, 0xcc),
        radius: 0,
        gap: 2.0,
        pad: 12.0,
        header: 30.0,
        margin: 0.0,
        tabs_h: 38.0,
        font: Font::Cascadia,
        tabs: Tabs::Rounded,
        widget_radius: 4,
        window_radius: 8,
        input_radius: 4,
        shadow: false,
        tint: [0, 0, 0],
    },
    Theme {
        id: "fruit",
        name: "Fruit Company",
        blurb: "Inspired by the macOS Terminal Pro profile",
        glow: true,
        halo: 0.0,
        bg: rgb(0x00, 0x00, 0x00),
        bg2: rgb(0x00, 0x00, 0x00),
        pane_bg: rgb(0x00, 0x00, 0x00),
        titlebar: rgb(0x2d, 0x2d, 0x2d),
        border: rgb(0x33, 0x33, 0x33),
        focus: rgb(0x0a, 0x84, 0xff),
        glow2: rgb(0x0a, 0x84, 0xff),
        accent: rgb(0xe6, 0xe6, 0x00),
        dim: rgb(0x80, 0x80, 0x80),
        green: rgb(0x00, 0xd9, 0x00),
        red: rgb(0xe6, 0x00, 0x00),
        bash: rgb(0xe6, 0x00, 0xe6),
        selection: rgb(0x41, 0x41, 0x41),
        hover: rgb(0x1a, 0x1a, 0x1a),
        key: rgb(0x00, 0xe6, 0xe6),
        info: rgb(0x00, 0xa6, 0xb2),
        attention: rgb(0xe6, 0xe6, 0x00),
        text: rgb(0xf2, 0xf2, 0xf2),
        radius: 10,
        gap: 6.0,
        pad: 10.0,
        header: 28.0,
        margin: 6.0,
        tabs_h: 34.0,
        font: Font::DejaVu,
        tabs: Tabs::Rounded,
        widget_radius: 6,
        window_radius: 12,
        input_radius: 6,
        shadow: true,
        tint: [-13, -13, -13],
    },
    Theme {
        id: "jetbrainy",
        name: "Jet Brainy",
        blurb: "Inspired by the JetBrains dark UI and Darcula",
        glow: true,
        halo: 0.0,
        bg: rgb(0x2b, 0x2d, 0x30),
        bg2: rgb(0x2b, 0x2d, 0x30),
        pane_bg: rgb(0x1e, 0x1f, 0x22),
        titlebar: rgb(0x2b, 0x2d, 0x30),
        border: rgb(0x39, 0x3b, 0x40),
        focus: rgb(0x35, 0x74, 0xf0),
        glow2: rgb(0x35, 0x74, 0xf0),
        accent: rgb(0xcc, 0x78, 0x32),
        dim: rgb(0x86, 0x8a, 0x91),
        green: rgb(0x57, 0x96, 0x5c),
        red: rgb(0xbd, 0x57, 0x57),
        bash: rgb(0x98, 0x76, 0xaa),
        selection: rgb(0x2e, 0x43, 0x6e),
        hover: rgb(0x2b, 0x2d, 0x30),
        key: rgb(0x6b, 0x9b, 0xfa),
        info: rgb(0x54, 0x8a, 0xf7),
        attention: rgb(0xd6, 0xae, 0x58),
        text: rgb(0xce, 0xd0, 0xd6),
        radius: 0,
        gap: 2.0,
        pad: 12.0,
        header: 32.0,
        margin: 0.0,
        tabs_h: 38.0,
        font: Font::JetBrains,
        tabs: Tabs::Underline,
        widget_radius: 4,
        window_radius: 8,
        input_radius: 4,
        shadow: false,
        tint: [20, 21, 24],
    },
    Theme {
        id: "atomic",
        name: "Atomic Dark",
        blurb: "Inspired by Atom One Dark",
        glow: true,
        halo: 0.0,
        bg: rgb(0x21, 0x25, 0x2b),
        bg2: rgb(0x21, 0x25, 0x2b),
        pane_bg: rgb(0x28, 0x2c, 0x34),
        titlebar: rgb(0x21, 0x25, 0x2b),
        border: rgb(0x18, 0x1a, 0x1f),
        focus: rgb(0x52, 0x8b, 0xff),
        glow2: rgb(0x52, 0x8b, 0xff),
        accent: rgb(0xd1, 0x9a, 0x66),
        dim: rgb(0x82, 0x89, 0x97),
        green: rgb(0x98, 0xc3, 0x79),
        red: rgb(0xe0, 0x6c, 0x75),
        bash: rgb(0xc6, 0x78, 0xdd),
        selection: rgb(0x3e, 0x44, 0x51),
        hover: rgb(0x2c, 0x31, 0x3a),
        key: rgb(0x61, 0xaf, 0xef),
        info: rgb(0x61, 0xaf, 0xef),
        attention: rgb(0xe5, 0xc0, 0x7b),
        text: rgb(0xab, 0xb2, 0xbf),
        radius: 0,
        gap: 2.0,
        pad: 12.0,
        header: 30.0,
        margin: 0.0,
        tabs_h: 36.0,
        font: Font::DejaVu,
        tabs: Tabs::Square,
        widget_radius: 3,
        window_radius: 6,
        input_radius: 3,
        shadow: false,
        tint: [31, 36, 44],
    },
    Theme {
        id: "octo",
        name: "Octo Dark",
        blurb: "Inspired by GitHub Dark",
        glow: true,
        halo: 0.0,
        bg: rgb(0x01, 0x04, 0x09),
        bg2: rgb(0x01, 0x04, 0x09),
        pane_bg: rgb(0x0d, 0x11, 0x17),
        titlebar: rgb(0x01, 0x04, 0x09),
        border: rgb(0x30, 0x36, 0x3d),
        focus: rgb(0x2f, 0x81, 0xf7),
        glow2: rgb(0xf7, 0x81, 0x66),
        accent: rgb(0xf0, 0x88, 0x3e),
        dim: rgb(0x7d, 0x85, 0x90),
        green: rgb(0x3f, 0xb9, 0x50),
        red: rgb(0xf8, 0x51, 0x49),
        bash: rgb(0xbc, 0x8c, 0xff),
        selection: rgb(0x15, 0x29, 0x4a),
        hover: rgb(0x16, 0x1b, 0x22),
        key: rgb(0xa5, 0xd6, 0xff),
        info: rgb(0x58, 0xa6, 0xff),
        attention: rgb(0xd2, 0x99, 0x22),
        text: rgb(0xe6, 0xed, 0xf3),
        radius: 6,
        gap: 8.0,
        pad: 16.0,
        header: 38.0,
        margin: 8.0,
        tabs_h: 38.0,
        font: Font::Consolas,
        tabs: Tabs::Underline,
        widget_radius: 6,
        window_radius: 12,
        input_radius: 6,
        shadow: false,
        tint: [1, 6, 12],
    },
    Theme {
        id: "kai",
        name: "Sublime Kai",
        blurb: "Inspired by Monokai",
        glow: true,
        halo: 0.0,
        bg: rgb(0x1e, 0x1f, 0x1c),
        bg2: rgb(0x1e, 0x1f, 0x1c),
        pane_bg: rgb(0x27, 0x28, 0x22),
        titlebar: rgb(0x1e, 0x1f, 0x1c),
        border: rgb(0x41, 0x43, 0x39),
        focus: rgb(0x99, 0x94, 0x7c),
        glow2: rgb(0x99, 0x94, 0x7c),
        accent: rgb(0xfd, 0x97, 0x1f),
        dim: rgb(0x88, 0x84, 0x6f),
        green: rgb(0xa6, 0xe2, 0x2e),
        red: rgb(0xf9, 0x26, 0x72),
        bash: rgb(0xae, 0x81, 0xff),
        selection: rgb(0x57, 0x5a, 0x5a),
        hover: rgb(0x3e, 0x3d, 0x32),
        key: rgb(0xae, 0x81, 0xff),
        info: rgb(0x66, 0xd9, 0xef),
        attention: rgb(0xe6, 0xdb, 0x74),
        text: rgb(0xf8, 0xf8, 0xf2),
        radius: 0,
        gap: 2.0,
        pad: 10.0,
        header: 28.0,
        margin: 0.0,
        tabs_h: 34.0,
        font: Font::Consolas,
        tabs: Tabs::Rounded,
        widget_radius: 3,
        window_radius: 4,
        input_radius: 2,
        shadow: false,
        tint: [30, 31, 24],
    },
    Theme {
        id: "dracula",
        name: "Dracula",
        blurb: "The Dracula palette",
        glow: true,
        halo: 0.0,
        bg: rgb(0x21, 0x22, 0x2c),
        bg2: rgb(0x21, 0x22, 0x2c),
        pane_bg: rgb(0x28, 0x2a, 0x36),
        titlebar: rgb(0x21, 0x22, 0x2c),
        border: rgb(0x44, 0x47, 0x5a),
        focus: rgb(0xbd, 0x93, 0xf9),
        glow2: rgb(0xbd, 0x93, 0xf9),
        accent: rgb(0xff, 0xb8, 0x6c),
        dim: rgb(0x62, 0x72, 0xa4),
        green: rgb(0x50, 0xfa, 0x7b),
        red: rgb(0xff, 0x55, 0x55),
        bash: rgb(0xff, 0x79, 0xc6),
        selection: rgb(0x44, 0x47, 0x5a),
        hover: rgb(0x34, 0x37, 0x46),
        key: rgb(0xbd, 0x93, 0xf9),
        info: rgb(0x8b, 0xe9, 0xfd),
        attention: rgb(0xf1, 0xfa, 0x8c),
        text: rgb(0xf8, 0xf8, 0xf2),
        radius: 8,
        gap: 6.0,
        pad: 14.0,
        header: 34.0,
        margin: 6.0,
        tabs_h: 34.0,
        font: Font::Cascadia,
        tabs: Tabs::Rounded,
        widget_radius: 6,
        window_radius: 10,
        input_radius: 8,
        shadow: true,
        tint: [31, 33, 47],
    },
    Theme {
        id: "nord",
        name: "Nord",
        blurb: "The Nord palette",
        glow: true,
        halo: 0.0,
        bg: rgb(0x27, 0x2c, 0x36),
        bg2: rgb(0x27, 0x2c, 0x36),
        pane_bg: rgb(0x2e, 0x34, 0x40),
        titlebar: rgb(0x27, 0x2c, 0x36),
        border: rgb(0x3b, 0x42, 0x52),
        focus: rgb(0x88, 0xc0, 0xd0),
        glow2: rgb(0x88, 0xc0, 0xd0),
        accent: rgb(0xd0, 0x87, 0x70),
        dim: rgb(0x7b, 0x88, 0xa1),
        green: rgb(0xa3, 0xbe, 0x8c),
        red: rgb(0xbf, 0x61, 0x6a),
        bash: rgb(0xb4, 0x8e, 0xad),
        selection: rgb(0x43, 0x4c, 0x5e),
        hover: rgb(0x35, 0x3c, 0x4a),
        key: rgb(0x81, 0xa1, 0xc1),
        info: rgb(0x88, 0xc0, 0xd0),
        attention: rgb(0xeb, 0xcb, 0x8b),
        text: rgb(0xd8, 0xde, 0xe9),
        radius: 6,
        gap: 6.0,
        pad: 14.0,
        header: 34.0,
        margin: 6.0,
        tabs_h: 34.0,
        font: Font::Cascadia,
        tabs: Tabs::Rounded,
        widget_radius: 4,
        window_radius: 8,
        input_radius: 6,
        shadow: false,
        tint: [38, 44, 58],
    },
    Theme {
        id: "solarized",
        name: "Solarized Dark",
        blurb: "The Solarized dark palette",
        glow: true,
        halo: 0.0,
        bg: rgb(0x00, 0x21, 0x2b),
        bg2: rgb(0x00, 0x21, 0x2b),
        pane_bg: rgb(0x00, 0x2b, 0x36),
        titlebar: rgb(0x00, 0x21, 0x2b),
        border: rgb(0x07, 0x36, 0x42),
        focus: rgb(0x26, 0x8b, 0xd2),
        glow2: rgb(0x26, 0x8b, 0xd2),
        accent: rgb(0xcb, 0x4b, 0x16),
        dim: rgb(0x65, 0x7b, 0x83),
        green: rgb(0x85, 0x99, 0x00),
        red: rgb(0xdc, 0x32, 0x2f),
        bash: rgb(0xd3, 0x36, 0x82),
        selection: rgb(0x07, 0x36, 0x42),
        hover: rgb(0x05, 0x30, 0x3b),
        key: rgb(0x6c, 0x71, 0xc4),
        info: rgb(0x2a, 0xa1, 0x98),
        attention: rgb(0xb5, 0x89, 0x00),
        text: rgb(0x83, 0x94, 0x96),
        radius: 0,
        gap: 2.0,
        pad: 12.0,
        header: 30.0,
        margin: 0.0,
        tabs_h: 32.0,
        font: Font::DejaVu,
        tabs: Tabs::Square,
        widget_radius: 2,
        window_radius: 4,
        input_radius: 2,
        shadow: false,
        tint: [-13, 34, 47],
    },
    Theme {
        id: "gruvbox",
        name: "Gruvbox Dark",
        blurb: "The Gruvbox dark palette",
        glow: true,
        halo: 0.0,
        bg: rgb(0x1d, 0x20, 0x21),
        bg2: rgb(0x1d, 0x20, 0x21),
        pane_bg: rgb(0x28, 0x28, 0x28),
        titlebar: rgb(0x1d, 0x20, 0x21),
        border: rgb(0x3c, 0x38, 0x36),
        focus: rgb(0xd7, 0x99, 0x21),
        glow2: rgb(0xd7, 0x99, 0x21),
        accent: rgb(0xfe, 0x80, 0x19),
        dim: rgb(0x92, 0x83, 0x74),
        green: rgb(0xb8, 0xbb, 0x26),
        red: rgb(0xfb, 0x49, 0x34),
        bash: rgb(0xd3, 0x86, 0x9b),
        selection: rgb(0x50, 0x49, 0x45),
        hover: rgb(0x32, 0x30, 0x2f),
        key: rgb(0x83, 0xa5, 0x98),
        info: rgb(0x8e, 0xc0, 0x7c),
        attention: rgb(0xfa, 0xbd, 0x2f),
        text: rgb(0xeb, 0xdb, 0xb2),
        radius: 0,
        gap: 2.0,
        pad: 12.0,
        header: 30.0,
        margin: 0.0,
        tabs_h: 32.0,
        font: Font::DejaVu,
        tabs: Tabs::Square,
        widget_radius: 0,
        window_radius: 2,
        input_radius: 0,
        shadow: false,
        tint: [31, 31, 31],
    },
    Theme {
        id: "tokyo",
        name: "Tokyo Night",
        blurb: "The Tokyo Night palette",
        glow: true,
        halo: 0.0,
        bg: rgb(0x16, 0x16, 0x1e),
        bg2: rgb(0x16, 0x16, 0x1e),
        pane_bg: rgb(0x1a, 0x1b, 0x26),
        titlebar: rgb(0x16, 0x16, 0x1e),
        border: rgb(0x29, 0x2e, 0x42),
        focus: rgb(0x7a, 0xa2, 0xf7),
        glow2: rgb(0x7a, 0xa2, 0xf7),
        accent: rgb(0xff, 0x9e, 0x64),
        dim: rgb(0x73, 0x7a, 0xa2),
        green: rgb(0x9e, 0xce, 0x6a),
        red: rgb(0xf7, 0x76, 0x8e),
        bash: rgb(0xbb, 0x9a, 0xf7),
        selection: rgb(0x2e, 0x3c, 0x64),
        hover: rgb(0x29, 0x2e, 0x42),
        key: rgb(0xbb, 0x9a, 0xf7),
        info: rgb(0x7d, 0xcf, 0xff),
        attention: rgb(0xe0, 0xaf, 0x68),
        text: rgb(0xc0, 0xca, 0xf5),
        radius: 8,
        gap: 6.0,
        pad: 14.0,
        header: 34.0,
        margin: 6.0,
        tabs_h: 34.0,
        font: Font::JetBrains,
        tabs: Tabs::Rounded,
        widget_radius: 6,
        window_radius: 10,
        input_radius: 8,
        shadow: true,
        tint: [16, 17, 29],
    },
    Theme {
        id: "mocha",
        name: "Catppuccin Mocha",
        blurb: "The Catppuccin Mocha palette",
        glow: true,
        halo: 0.0,
        bg: rgb(0x11, 0x11, 0x1b),
        bg2: rgb(0x11, 0x11, 0x1b),
        pane_bg: rgb(0x1e, 0x1e, 0x2e),
        titlebar: rgb(0x18, 0x18, 0x25),
        border: rgb(0x31, 0x32, 0x44),
        focus: rgb(0xcb, 0xa6, 0xf7),
        glow2: rgb(0xcb, 0xa6, 0xf7),
        accent: rgb(0xfa, 0xb3, 0x87),
        dim: rgb(0x7f, 0x84, 0x9c),
        green: rgb(0xa6, 0xe3, 0xa1),
        red: rgb(0xf3, 0x8b, 0xa8),
        bash: rgb(0xf5, 0xc2, 0xe7),
        selection: rgb(0x45, 0x47, 0x5a),
        hover: rgb(0x28, 0x28, 0x3a),
        key: rgb(0xb4, 0xbe, 0xfe),
        info: rgb(0x89, 0xb4, 0xfa),
        attention: rgb(0xf9, 0xe2, 0xaf),
        text: rgb(0xcd, 0xd6, 0xf4),
        radius: 12,
        gap: 8.0,
        pad: 16.0,
        header: 38.0,
        margin: 8.0,
        tabs_h: 38.0,
        font: Font::JetBrains,
        tabs: Tabs::Rounded,
        widget_radius: 10,
        window_radius: 16,
        input_radius: 12,
        shadow: true,
        tint: [20, 20, 38],
    },
];

static CUR: AtomicUsize = AtomicUsize::new(0);

pub fn cur() -> &'static Theme {
    &THEMES[CUR.load(Ordering::Relaxed)]
}

pub fn index_of(id: &str) -> usize {
    THEMES.iter().position(|t| t.id == id).unwrap_or(0)
}

pub fn set(index: usize, ctx: &egui::Context) {
    CUR.store(index.min(THEMES.len() - 1), Ordering::Relaxed);
    apply(ctx);
}

pub fn accent() -> Color32 {
    cur().accent
}
pub fn dim() -> Color32 {
    cur().dim
}
pub fn green() -> Color32 {
    cur().green
}
pub fn red() -> Color32 {
    cur().red
}
pub fn bash() -> Color32 {
    cur().bash
}

/// A neutral grey from the original design, nudged towards the current theme's hue.
pub fn gray(v: u8) -> Color32 {
    tint(Color32::from_gray(v))
}

pub fn tint(c: Color32) -> Color32 {
    let t = cur().tint;
    if t == [0, 0, 0] {
        return c;
    }
    let v = c.r().max(c.g()).max(c.b()) as f32 / 255.0;
    let k = (1.0 - v) * (1.0 - v);
    let ch = |x: u8, d: i16| (x as f32 + d as f32 * k).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(ch(c.r(), t[0]), ch(c.g(), t[1]), ch(c.b(), t[2]), c.a())
}

pub fn alpha(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0) as u8)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// A soft halo around `rect`. Paint it before whatever sits on top.
pub fn halo(painter: &egui::Painter, rect: egui::Rect, radius: u8, color: Color32, strength: f32, blur: u8) {
    let strength = strength * cur().halo;
    if strength < 0.01 {
        return;
    }
    let shadow = egui::epaint::Shadow { offset: [0, 0], blur, spread: 2, color: alpha(color, strength) };
    painter.add(shadow.as_shape(rect, radius));
}

/// A quiet drop shadow that lifts a surface off the background.
pub fn lift(painter: &egui::Painter, rect: egui::Rect, radius: u8) {
    let shadow = egui::epaint::Shadow { offset: [0, 3], blur: 14, spread: 0, color: alpha(Color32::BLACK, 0.4) };
    painter.add(shadow.as_shape(rect, radius));
}

/// Four-corner gradient fill.
pub fn gradient(painter: &egui::Painter, rect: egui::Rect, tl: Color32, tr: Color32, bl: Color32, br: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), tl);
    mesh.colored_vertex(rect.right_top(), tr);
    mesh.colored_vertex(rect.left_bottom(), bl);
    mesh.colored_vertex(rect.right_bottom(), br);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    painter.add(egui::Shape::mesh(mesh));
}

pub fn ui_font(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("ui".into()))
}

pub fn ui_bold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("uib".into()))
}

/// Smoothstep: turns a linear 0..1 animation into an eased one.
pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A large, very soft blob of light for backdrops.
pub fn blob(painter: &egui::Painter, center: egui::Pos2, radius: f32, color: Color32, strength: f32) {
    // A triangle fan with a smooth falloff; one big blurred rect shows tessellation seams.
    const SEGMENTS: u32 = 56;
    const RINGS: [(f32, f32); 4] = [(0.25, 0.86), (0.5, 0.5), (0.75, 0.16), (1.0, 0.0)];
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, alpha(color, strength));
    for (scale, fade) in RINGS {
        for s in 0..SEGMENTS {
            let a = s as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
            mesh.colored_vertex(center + egui::vec2(a.cos(), a.sin()) * radius * scale, alpha(color, strength * fade));
        }
    }
    for s in 0..SEGMENTS {
        let n = (s + 1) % SEGMENTS;
        mesh.add_triangle(0, 1 + s, 1 + n);
        for ring in 0..RINGS.len() as u32 - 1 {
            let (a, b) = (1 + ring * SEGMENTS, 1 + (ring + 1) * SEGMENTS);
            mesh.add_triangle(a + s, b + s, b + n);
            mesh.add_triangle(a + s, b + n, a + n);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// A bright line with a fading tail, travelling clockwise round the edge of `rect`.
pub fn runner(painter: &egui::Painter, rect: egui::Rect, radius: u8, color: Color32, time: f64) {
    use std::f32::consts::{FRAC_PI_2, PI};
    // The path sits one pixel inside the pane, so its corners are one pixel tighter too.
    let r = (radius as f32 - 1.0).max(0.0).min(rect.width() / 2.0).min(rect.height() / 2.0);
    let (w, h) = (rect.width() - 2.0 * r, rect.height() - 2.0 * r);
    let arc = FRAC_PI_2 * r;
    let total = 2.0 * (w + h) + 4.0 * arc;
    if total < 8.0 {
        return;
    }
    let corner = |cx: f32, cy: f32, a: f32| egui::pos2(cx + r * a.cos(), cy + r * a.sin());
    let point = |d: f32| -> egui::Pos2 {
        let mut d = d.rem_euclid(total);
        if d < w {
            return egui::pos2(rect.left() + r + d, rect.top());
        }
        d -= w;
        if d < arc {
            return corner(rect.right() - r, rect.top() + r, -FRAC_PI_2 + d / r);
        }
        d -= arc;
        if d < h {
            return egui::pos2(rect.right(), rect.top() + r + d);
        }
        d -= h;
        if d < arc {
            return corner(rect.right() - r, rect.bottom() - r, d / r);
        }
        d -= arc;
        if d < w {
            return egui::pos2(rect.right() - r - d, rect.bottom());
        }
        d -= w;
        if d < arc {
            return corner(rect.left() + r, rect.bottom() - r, FRAC_PI_2 + d / r);
        }
        d -= arc;
        if d < h {
            return egui::pos2(rect.left(), rect.bottom() - r - d);
        }
        d -= h;
        if r > 0.0 { corner(rect.left() + r, rect.top() + r, PI + d / r) } else { rect.left_top() }
    };
    // Constant speed, so big and small panes feel the same.
    let head = (time * 520.0).rem_euclid(total as f64) as f32;
    let tail = (total * 0.3).clamp(120.0, 700.0).min(total * 0.8);
    // One strip of triangles, coloured by how far along the tail each point is. egui's own coloured
    // line has to find that out again for every corner it makes, by position, which took
    // milliseconds a frame for each working pane.
    let steps = (tail / 2.0).ceil().max(2.0) as usize;
    let points: Vec<egui::Pos2> = (0..=steps).map(|k| point(head - tail * (1.0 - k as f32 / steps as f32))).collect();
    // Two points wide, with a pixel at each edge to fade out over.
    let feather = 1.0 / painter.ctx().pixels_per_point();
    let (solid, edge) = (1.0 - feather / 2.0, 1.0 + feather / 2.0);
    let mut mesh = egui::Mesh::default();
    mesh.reserve_vertices(4 * points.len());
    mesh.reserve_triangles(6 * steps);
    for (k, p) in points.iter().enumerate() {
        let along = points[(k + 1).min(steps)] - points[k.saturating_sub(1)];
        let side = along.normalized().rot90();
        let done = k as f32 / steps as f32;
        let color = alpha(color, done * done);
        for (out, color) in [(-edge, Color32::TRANSPARENT), (-solid, color), (solid, color), (edge, Color32::TRANSPARENT)] {
            mesh.colored_vertex(*p + side * out, color);
        }
        if k > 0 {
            let (a, b) = (4 * (k as u32 - 1), 4 * k as u32);
            for n in 0..3 {
                mesh.add_triangle(a + n, a + n + 1, b + n);
                mesh.add_triangle(a + n + 1, b + n + 1, b + n);
            }
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

#[cfg(test)]
mod runner_tests {
    use super::*;

    /// The line stays on the edge of the pane, bright at its head and gone at its tail.
    #[test]
    fn the_line_runs_along_the_edge() {
        let ctx = egui::Context::default();
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(500.0, 300.0));
        for (radius, time) in [(12, 1.3), (0, 2.9), (6, 0.2)] {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| runner(ui.painter(), rect, radius, Color32::WHITE, time));
            out.textures_delta.clear();
            let mesh = out.shapes.iter().find_map(|s| if let egui::Shape::Mesh(m) = &s.shape { Some(m.clone()) } else { None }).expect("a line");
            assert!(mesh.is_valid() && mesh.vertices.len() < 4000, "{} vertices", mesh.vertices.len());
            assert!(mesh.vertices.iter().all(|v| rect.expand(2.0).contains(v.pos) && !rect.shrink(8.0).contains(v.pos)));
            let light: Vec<u8> = mesh.vertices.iter().map(|v| v.color.a()).collect();
            assert_eq!((light[1], light[light.len() - 2]), (0, 255));
        }
    }
}

/// Scales a corner radius designed for the roundest themes down to the current theme's.
pub fn round(r: u8) -> u8 {
    (r as u16 * cur().widget_radius.min(8) as u16 / 8) as u8
}

fn apply(ctx: &egui::Context) {
    let t = cur();
    crate::fonts::install(ctx, t.font);
    ctx.global_style_mut(|style| {
        let v = &mut style.visuals;
        v.panel_fill = t.bg;
        v.override_text_color = Some(t.text);
        v.window_fill = gray(0x14);
        v.extreme_bg_color = gray(0x12);
        let base = egui::Visuals::dark();
        v.hyperlink_color = if t.glow { t.info } else { Color32::from_rgb(0x3b, 0x8e, 0xea) };
        v.selection.bg_fill = if t.glow { t.selection } else { Color32::from_rgb(0x26, 0x4f, 0x78) };
        v.window_stroke = base.window_stroke;
        v.window_corner_radius = base.window_corner_radius;
        v.menu_corner_radius = base.menu_corner_radius;
        v.window_shadow = base.window_shadow;
        v.popup_shadow = base.popup_shadow;
        v.widgets = base.widgets;
        let mut spacing = egui::style::Spacing::default();
        spacing.scroll.floating = true;
        if t.glow {
            v.window_stroke = egui::Stroke::new(1.0, mix(t.border, Color32::WHITE, 0.10));
            v.window_fill = mix(t.pane_bg, t.bg2, 0.5);
            v.window_corner_radius = egui::CornerRadius::same(t.window_radius);
            v.menu_corner_radius = egui::CornerRadius::same(t.window_radius.min(12));
            v.window_shadow = egui::epaint::Shadow { offset: [0, 10], blur: 48, spread: 2, color: alpha(Color32::BLACK, 0.5) };
            v.popup_shadow = egui::epaint::Shadow { offset: [0, 6], blur: 28, spread: 0, color: alpha(Color32::BLACK, 0.6) };
            spacing.item_spacing = egui::vec2(9.0, 8.0);
            spacing.button_padding = egui::vec2(11.0, 6.0);
            spacing.window_margin = egui::Margin::same(20);
            spacing.menu_margin = egui::Margin::same(10);
            spacing.interact_size.y = 26.0;
            for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
                w.bg_fill = tint(w.bg_fill);
                w.weak_bg_fill = tint(w.weak_bg_fill);
                w.bg_stroke.color = tint(w.bg_stroke.color);
                w.corner_radius = egui::CornerRadius::same(t.widget_radius);
            }
            v.widgets.hovered.bg_stroke.color = t.focus;
            v.widgets.active.bg_stroke.color = t.focus;
        }
        style.spacing = spacing;
    });
}
