//! The logos of the servers a source can be on, [`server_logo`]: bundled
//! PNGs from [selfh.st/icons](https://selfh.st/icons/) (CC BY 4.0, credited
//! in both apps' About by [`logo_credit`]), drawn only to name the server
//! someone is connected to, never as part of either app's own look.
//!
//! Each logo was rendered from its SVG once, when it was added, at 16, 32,
//! 64 and 128 pixels square (16, 32 and 64 points at 1× and 2×), so no SVG
//! renderer ships. A logo asked for at some size is drawn from the smallest
//! of those that covers it at the window's pixels per point, decoded the
//! first time it's wanted and kept for the context's life.
//!
//! The kit doesn't know which app it serves or what the app calls its
//! kinds: the app maps its own kind of source to a [`ServerKind`], and a
//! kind with no logo (a plain OpenSubsonic server, a folder on this
//! computer) gets `None`, so the caller draws the icon it always has.

use super::text::link_sized;
use crate::theme::Tokens;
use egui::{Context, FontId, Image, TextureHandle, Ui, vec2};

/// What a source is served by, as far as its logo goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServerKind {
    Audiobookshelf,
    Navidrome,
    Jellyfin,
    Plex,
    Emby,
    /// An OpenSubsonic server that isn't known to be one of the above: no
    /// logo.
    OpenSubsonic,
    /// Files on this computer: no logo.
    LocalFolder,
}

impl ServerKind {
    /// Every kind.
    pub const ALL: [ServerKind; 7] = [Self::Audiobookshelf, Self::Navidrome, Self::Jellyfin, Self::Plex, Self::Emby, Self::OpenSubsonic, Self::LocalFolder];

    /// Whether [`server_logo`] has a logo for it.
    pub fn has_logo(self) -> bool {
        stem(self).is_some()
    }
}

/// Which version of a logo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LogoStyle {
    /// The project's own colours: onboarding's tiles, a source's row.
    Color,
    /// One colour that reads on the theme's ground, black in a light theme
    /// and white in a dark one, to sit with the theme's monochrome icons.
    OneColor,
}

/// The pixel sizes each logo was rendered at.
const BUCKETS: [u32; 4] = [16, 32, 64, 128];

/// A file's version of a logo: the colour one, or the one-colour one for a
/// dark ground ("light", white) or a light one ("dark", black). In the
/// order of [`FILES`]' columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Variant {
    Color,
    Light,
    Dark,
}

/// `kind`'s logo in `style` for `ui`'s theme, as an image `size` points
/// square, or `None` for a kind without one. It's drawn from the smallest
/// rendering that covers `size` at the window's pixels per point.
pub fn server_logo(ui: &Ui, kind: ServerKind, style: LogoStyle, size: f32) -> Option<Image<'static>> {
    let variant = match style {
        LogoStyle::Color => Variant::Color,
        LogoStyle::OneColor if ui.visuals().dark_mode => Variant::Light,
        LogoStyle::OneColor => Variant::Dark,
    };
    let px = bucket(size * ui.ctx().pixels_per_point());
    let tex = texture(ui.ctx(), kind, variant, px)?;
    Some(Image::new((tex.id(), vec2(size, size))))
}

/// About's credit for the logos: "Server logos by selfh.st/icons, CC BY
/// 4.0", the source and the licence each a link.
pub fn logo_credit(ui: &mut Ui) {
    logo_credit_sized(ui, 0.0);
}

/// [`logo_credit`] on a line at least `height` tall, as each of its links
/// is: a thumb's, on a touch screen.
pub fn logo_credit_sized(ui: &mut Ui, height: f32) {
    let t = Tokens::of(ui);
    let font = FontId::proportional(13.0);
    let line = ui.spacing().interact_size.y.max(height);
    ui.scope(|ui| {
        // The line starts this tall, so its first words sit level with the links.
        ui.spacing_mut().interact_size.y = line;
        ui.horizontal_wrapped(|ui| credit(ui, &t, font, height));
    });
}

fn credit(ui: &mut Ui, t: &Tokens, font: FontId, height: f32) {
    ui.spacing_mut().item_spacing.x = 0.0;
    ui.label(egui::RichText::new("Server logos by ").font(font.clone()).color(t.muted));
    if link_sized(ui, "selfh.st/icons", font.clone(), t.accent, height).clicked() {
        ui.ctx().open_url(egui::OpenUrl::new_tab("https://selfh.st/icons/"));
    }
    ui.label(egui::RichText::new(", ").font(font.clone()).color(t.muted));
    if link_sized(ui, "CC BY 4.0", font, t.accent, height).clicked() {
        ui.ctx().open_url(egui::OpenUrl::new_tab("https://creativecommons.org/licenses/by/4.0/"));
    }
}

/// The smallest rendering at least `px` pixels across, or the largest.
fn bucket(px: f32) -> u32 {
    BUCKETS.into_iter().find(|&b| b as f32 >= px).unwrap_or(BUCKETS[BUCKETS.len() - 1])
}

/// The logo's texture, decoded and uploaded the first time it's wanted.
fn texture(ctx: &Context, kind: ServerKind, variant: Variant, px: u32) -> Option<TextureHandle> {
    let png = png(kind, variant, px)?;
    let id = egui::Id::unique("kit-server-logo").with((kind, variant, px));
    if let Some(tex) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return Some(tex);
    }
    let decoded = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .inspect_err(|e| tracing::warn!("server logo {kind:?} {variant:?} at {px} px: {e}"))
        .ok()?
        .to_rgba8();
    let image = egui::ColorImage::from_rgba_unmultiplied([decoded.width() as usize, decoded.height() as usize], decoded.as_raw());
    let tex = ctx.load_texture(format!("server-logo-{kind:?}-{variant:?}-{px}"), image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

/// The files' stem for a kind with a logo.
fn stem(kind: ServerKind) -> Option<&'static str> {
    match kind {
        ServerKind::Audiobookshelf => Some("audiobookshelf"),
        ServerKind::Navidrome => Some("navidrome"),
        ServerKind::Jellyfin => Some("jellyfin"),
        ServerKind::Plex => Some("plex"),
        ServerKind::Emby => Some("emby"),
        ServerKind::OpenSubsonic | ServerKind::LocalFolder => None,
    }
}

/// Every logo's files: by stem, then [`Variant`], then [`BUCKETS`].
macro_rules! files {
    ($($name:literal),*) => {
        &[$(($name, [files!(@sizes $name, "color"), files!(@sizes $name, "light"), files!(@sizes $name, "dark")]),)*]
    };
    (@sizes $name:literal, $style:literal) => {
        [
            include_bytes!(concat!("../../assets/servers/", $name, "-", $style, "-16.png")).as_slice(),
            include_bytes!(concat!("../../assets/servers/", $name, "-", $style, "-32.png")).as_slice(),
            include_bytes!(concat!("../../assets/servers/", $name, "-", $style, "-64.png")).as_slice(),
            include_bytes!(concat!("../../assets/servers/", $name, "-", $style, "-128.png")).as_slice(),
        ]
    };
}

type Files = [(&'static str, [[&'static [u8]; BUCKETS.len()]; 3])];
const FILES: &Files = files!("audiobookshelf", "navidrome", "jellyfin", "plex", "emby");

/// The bundled PNG for a kind, version and size.
fn png(kind: ServerKind, variant: Variant, px: u32) -> Option<&'static [u8]> {
    let stem = stem(kind)?;
    let (_, variants) = FILES.iter().find(|(name, _)| *name == stem)?;
    let size = BUCKETS.iter().position(|&b| b == px)?;
    Some(variants[variant as usize][size])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{self, ThemePref};

    /// What one call drew: the kind, style and size asked for, and the
    /// pixel size of the texture that came back, if any.
    type Seen = Vec<(ServerKind, LogoStyle, f32, Option<[usize; 2]>)>;

    /// Asks for every kind's logo in both styles at each of `sizes`, in
    /// `pref`'s theme at `ppp` pixels per point, and says what came back.
    fn every_logo(pref: ThemePref, ppp: f32, sizes: Vec<f32>) -> Seen {
        let mut h = egui_kittest::Harness::builder().with_pixels_per_point(ppp).build_ui_state(
            move |ui, (installed, seen): &mut (bool, Seen)| {
                if !std::mem::replace(installed, true) {
                    theme::install(ui.ctx(), pref);
                    ui.ctx().request_repaint();
                    return;
                }
                seen.clear();
                for kind in ServerKind::ALL {
                    for style in [LogoStyle::Color, LogoStyle::OneColor] {
                        for &size in &sizes {
                            let drawn = server_logo(ui, kind, style, size).map(|logo| {
                                assert_eq!(logo.size(), Some(vec2(size, size)), "drawn at the size asked for");
                                let egui::ImageSource::Texture(tex) = logo.source(ui.ctx()) else { panic!("a texture") };
                                let id = tex.id;
                                ui.ctx().tex_manager().read().meta(id).expect("uploaded").size
                            });
                            seen.push((kind, style, size, drawn));
                        }
                    }
                }
            },
            (false, Vec::new()),
        );
        h.run_steps(2);
        std::mem::take(&mut h.state_mut().1)
    }

    #[test]
    fn every_logo_loads_in_both_styles_at_every_size_in_both_themes() {
        for pref in [ThemePref::Light, ThemePref::Dark] {
            for ppp in [1.0, 2.0] {
                let seen = every_logo(pref, ppp, vec![16.0, 32.0, 64.0]);
                assert!(seen.iter().any(|s| s.0.has_logo()));
                for (kind, style, size, drawn) in seen.into_iter().filter(|s| s.0.has_logo()) {
                    let px = (size * ppp) as usize;
                    assert_eq!(drawn, Some([px, px]), "{kind:?} {style:?} at {size} pt, {ppp}x, {pref:?}");
                }
            }
        }
    }

    #[test]
    fn a_kind_without_a_logo_has_none() {
        for (kind, style, size, drawn) in every_logo(ThemePref::Light, 2.0, vec![16.0]) {
            let expected = !matches!(kind, ServerKind::OpenSubsonic | ServerKind::LocalFolder);
            assert_eq!(kind.has_logo(), expected, "{kind:?}");
            assert_eq!(drawn.is_some(), expected, "{kind:?} {style:?} at {size}");
        }
    }

    #[test]
    fn a_size_between_renderings_is_drawn_from_the_next_larger_one() {
        let px =
            |size: f32, ppp: f32| every_logo(ThemePref::Light, ppp, vec![size]).into_iter().find(|s| s.0 == ServerKind::Plex).and_then(|s| s.3).map(|[w, _]| w);
        assert_eq!(px(12.0, 1.0), Some(16));
        assert_eq!(px(14.0, 2.0), Some(32));
        assert_eq!(px(20.0, 1.0), Some(32));
        assert_eq!(px(40.0, 2.0), Some(128));
        assert_eq!(px(200.0, 2.0), Some(128), "past the largest, the largest");
    }
}
