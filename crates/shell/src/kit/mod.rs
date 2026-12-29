//! The look both apps are drawn with: every widget whose shape, colours and
//! spacing should match wherever it appears. A widget belongs here when
//! either app could use it as it is; what only makes sense in one app (Ond's
//! managed-settings tag, a track's colour) stays there as a thin wrapper.
//! Everything is re-exported here, so callers write `kit::switch`.
//!
//! - [`text`]: [`elide`], [`elide_middle`], [`elide_job`], the quiet
//!   [`link`] and [`link_line`] that underline on hover ([`link_sized`] in
//!   a thumb's target), a page's title
//!   ([`page_heading`], and [`touch_heading`] beside a picture on a phone), the muted
//!   [`section`] label, [`key_cap`] (a combo drawn as a key), [`chip`] (a
//!   finding in tinted text), and the one [`empty_state`].
//! - [`buttons`]: the filled [`primary`], [`secondary`], [`danger`] (and
//!   [`primary_unavailable`], [`secondary_danger`]; [`primary_sized`] and
//!   [`primary_unavailable_sized`] span a phone's column, and
//!   [`secondary_sized`], [`secondary_danger_sized`] and [`danger_sized`]
//!   are a thumb's height), the [`quiet_button`] (and
//!   [`quiet_button_sized`]),
//!   [`heart_button`] and [`hover_heart`], [`tile_button`] (round, on a
//!   tile's art), [`chip_button`] (a small tinted chip, Rede's speed and
//!   sleep timer),
//!   and the [`focus_ring`] every self-painted control shows under Tab.
//! - [`controls`]: the segmented pill ([`segmented`], [`segmented_wide`]
//!   and [`segmented_wide_touch`],
//!   [`choice`]; [`icon_choice`] for icons), [`thin_slider`] (and [`thin_slider_marked`], and
//!   [`thin_slider_sized`] in a thumb's target, [`thin_slider_in_page`] where
//!   a page scrolls under it; [`step_slider`] steps a
//!   whole number on one, beside its [`readout`]), [`switch`]
//!   (and [`switch_tinted`], [`switch_sized`] in a thumb's target, and
//!   [`paint_switch`] for a target of the caller's), [`stepper`] and its
//!   [`step_button`], [`choice_chip`] (one of a grid of choices, lit when
//!   on) and [`stepper_chip`] (one whose value is the user's own, stepped in
//!   place), and the [`accent_swatches`]. Each has a form for a touch
//!   screen: [`stepper_sized`], [`step_button_sized`], [`choice_chip_sized`],
//!   [`stepper_chip_sized`], [`step_slider_sized`], [`choice_touch`],
//!   [`choice_fitted_touch`] and [`accent_swatches_touch`].
//! - [`form`]: a form's pieces, for signing in and a source's settings: a
//!   [`TextField`] with its [`field_label`], [`field_error`] and
//!   [`field_help`], the full-width [`form_button`] ([`form_button_sized`] at a thumb's height; the main way in, or a
//!   quieter one, either able to say it's waiting), the [`or_divider`]
//!   between two ways in, a [`notice`] to read, and a [`folder_list`] (the
//!   folders a source reads, each with a ×, and Choose folder…).
//! - [`gestures`]: [`back_swipe`], a swipe in from the left edge that
//!   slides the page away to go back ([`BACK_EDGE`] and [`BACK_COMMIT`] are
//!   where it starts and how far it goes; [`under_rect`] and
//!   [`paint_swipe_shade`] draw the page it uncovers); [`pull_refresh`], a
//!   pull down from a page's top to refresh it ([`note_scroll`] tells it
//!   where the page is, [`paint_pull`] draws it); and for a
//!   row carried along a list, the [`finger`] holding it and how fast the
//!   list scrolls under it ([`edge_scroll`]).
//! - [`logos`]: [`server_logo`], the bundled logo of the server a source
//!   is on ([`ServerKind`]), in colour or one colour for the theme
//!   ([`LogoStyle`]), and About's [`logo_credit`] for them ([`logo_credit_sized`] on a
//!   thumb's line).
//! - [`rows`]: a [`group`] of [`setting`]s (or [`row_with`] and its
//!   [`Head`], or [`row_sized`] for a taller control), hairlines between
//!   them ([`divider`]), [`managed`] to lock one, and [`switch_setting`],
//!   a row a touch screen flips whole, and [`choice_setting`], choices that go
//!   under their name where they crowd it ([`TOUCH_TARGET`] is a thumb's least); [`kv_section`], [`kv_row`] and [`kv_text`] (a label and its value,
//!   the values lined up, as an info panel lists facts); [`row_fill`] (a list
//!   row's selection or hover), and a touch list row's [`row_more`] and
//!   [`row_grip`]; [`LIST_W`], the widest a list of rows grows;
//!   and [`sidebar_row`] (or [`sidebar_row_logo`], led by a server's logo).
//! - [`menus`]: [`popover`] (or [`popover_at`]) in the theme's frame,
//!   [`padded`] to line a block up with its rows, [`popover_title`],
//!   [`popover_rule`], [`menu_row`] (a command), [`check_row`] (one of a
//!   set of choices) and [`nested_check_row`] (one under the row above it,
//!   with a count), [`info_row`] (a fact), [`switch_row`] (or
//!   [`switch_row_sized`]), and [`menu_label`] (a quiet button with a
//!   chevron that opens one; [`menu_label_sized`] at a thumb's height) or [`menu_heading`] (a
//!   section heading that does); and a [`menu`] or [`context_menu`] of plain
//!   buttons, sized for a thumb by its [`menu_body`].
//! - [`sheets`]: [`sheet_frame`] (the frame a sheet over the window is drawn
//!   in), [`sheet_header`] (its title, and a × that closes it), a question
//!   in one ([`confirm`], its verb in red, or [`ask`], filled; [`dialog_w`] fits
//!   one to a phone), and the
//!   [`shortcuts_sheet`] that sets out an app's [`ShortcutGroup`]s.
//! - [`sources`]: a source as the app describes it ([`SourceInfo`]), the
//!   [`source_dot`] in its colour (and [`source_dots`], stacked, for All
//!   sources; [`source_dot_lead`] in front of a line of text,
//!   [`source_dot_after`] and [`text_then_dots`] after one,
//!   [`source_label`], a dot and a name as one item, and [`source_cell`],
//!   one in a table's Source column, or [`sources_cell`], several), and the sidebar's
//!   foot, [`source_switcher`]: what's in scope
//!   ([`SourceSwitcher`], drawn in the app's [`SwitcherLook`] at its
//!   [`SwitcherPlace`]) and a menu to change it, which says what was picked
//!   as a [`SourcePick`].
//! - [`source_row`](mod@source_row): a source in Settings' Sources tab,
//!   [`source_row`](fn@source_row) ([`SourceRow`]): its dot, its server's logo, name, kind and
//!   state, and a menu ([`SourceRowMenu`]) to rename it in place, recolour
//!   it with the [`source_color_picker`], sync it, sign out or remove it,
//!   which says what was chosen as a [`SourceRowEvent`].
//! - [`source_chips`](mod@source_chips): the filter chips over a library
//!   page in All sources, [`source_chips`](fn@source_chips), read from an
//!   [`accounts::Scope`], which say what was clicked as a [`SourceChip`].
//! - [`onboarding`](mod@onboarding): the first-run sheet,
//!   [`onboarding`](fn@onboarding): the app's welcome line over the kinds
//!   of source it can add ([`SourceKind`]), a kind's form once picked, and
//!   the sources added so far, with Add another and Done. The app holds
//!   where it is ([`OnboardingStep`]) and gets back what happened as an
//!   [`OnboardingEvent`].
//! - [`palette`](mod@palette): the command [`palette`](fn@palette) over the window (⌘K),
//!   filled by the app's [`PaletteRows`], with its [`PaletteState`] and
//!   [`palette_icon_tile`] for a row without a cover; and the sidebar's
//!   [`search_field`] that opens it.
//! - [`settings`]: the Settings window over the app ([`settings_window`],
//!   which says what happened in a [`SettingsWindow`]), its tab list
//!   ([`settings_nav`], its width [`SETTINGS_NAV_W`]), the pane beside it
//!   ([`settings_pane`]), and About's [`about_header`] with the
//!   [`app_icon`].
//! - [`covers`]: what's drawn for an item without art: a
//!   [`generated_cover`] (a ground in a colour picked from a seed, the
//!   title set on it), a [`generated_disc`] (a person's initials) and the
//!   bare [`generated_ground`];
//!   and what's laid over any cover to say how far along it is
//!   ([`cover_progress`], a line along its foot; [`cover_badge`], a round
//!   badge in its corner), with [`progress_bar`], the same line on its own.
//! - [`charts`]: figures as pictures, each part on a [`card`] under its
//!   [`card_heading`]: a [`stat_tile`] (and
//!   [`tile_columns`] to lay a row of them out), a [`bar_chart`], a
//!   [`level_grid`] of shaded cells (a calendar of days) with its
//!   [`level_legend`], and a [`share_bar`].
//! - [`download`]: the [`DownloadMark`] painted by [`download_mark`] on
//!   whatever is downloaded or on its way (a check in a ring, a filling
//!   ring, a warning), and the [`download_button`] beside a page's Play
//!   ([`download_button_sized`] under a phone's).
//! - [`nav`]: [`nav_row`], the row above a page's heading with back,
//!   forward and the breadcrumb, which says what was clicked as a
//!   [`NavClick`].
//! - [`tasks`]: [`task_row`], a server's job ([`TaskRow`]) as a row: a
//!   spinner, a bar or how it ended ([`TaskState`]), its line (an elapsed
//!   time that ticks once a second), and one [`TaskAction`] (Cancel).
//! - [`toasts`]: [`Toasts`], the messages over the foot of the window, in
//!   one column of one width: notices fade, errors (with a Retry, through
//!   [`Toasts::error`]) and offers stay until clicked away, and a
//!   [`Toasts::note`] fades with its button (an Undo).
//! - [`updates`](mod@updates): what an app says about its own updates:
//!   About's [`about_updates`] (drawn from [`AboutUpdates`]: Check for
//!   updates and Install updates automatically, the channel, how the last
//!   look went or a newer version with Download and Skip, or its download,
//!   Restart to Update or Retry, and its release notes), the sidebar's
//!   [`update_notice`] (worded by [`notice_label`]) and the rail's
//!   [`notice_dot`].

pub mod buttons;
pub mod charts;
pub mod controls;
pub mod covers;
pub mod download;
pub mod form;
pub mod gestures;
pub mod logos;
pub mod menus;
pub mod nav;
pub mod onboarding;
pub mod palette;
pub mod rows;
pub mod settings;
pub mod sheets;
pub mod source_chips;
pub mod source_row;
pub mod sources;
pub mod tasks;
pub mod text;
pub mod toasts;
pub mod updates;

pub use buttons::*;
pub use charts::*;
pub use controls::*;
pub use covers::*;
pub use download::*;
pub use form::*;
pub use gestures::*;
pub use logos::*;
pub use menus::*;
pub use nav::*;
pub use onboarding::*;
pub use palette::*;
pub use rows::*;
pub use settings::*;
pub use sheets::*;
pub use source_chips::*;
pub use source_row::*;
pub use sources::*;
pub use tasks::*;
pub use text::*;
pub use toasts::Toasts;
pub use updates::*;

/// This pass draws for a touch screen: the kit's menu rows, a sheet's ×
/// and its answers, the source switcher, its menu and its chips, a list of
/// folders and the first-run sheet's Back take a thumb's size ([`TOUCH_TARGET`]) rather than the desktop's. The app says
/// so each frame its compact layout draws, before anything that opens a
/// menu; a menu deep inside the kit can't be handed a size. Lasts the one
/// pass, as `csd::hide_when_maximized` does, so a window that grows back to
/// the desktop's size draws the desktop's controls on its next frame.
pub fn set_touch(ctx: &egui::Context) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(touch_id(), pass));
}

/// Whether this pass draws for a touch screen (see [`set_touch`]).
pub fn touch(ctx: &egui::Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<u64>(touch_id())) == Some(pass)
}

/// What the machine is called in a sentence, after "this": a computer, or a
/// device where the pass draws for a touch screen, as a phone isn't called
/// a computer.
pub fn machine(ctx: &egui::Context) -> &'static str {
    if touch(ctx) { "device" } else { "computer" }
}

fn touch_id() -> egui::Id {
    egui::Id::unique("kit-touch-pass")
}

/// A harness whose first frame installs the theme (its fonts arrive a
/// frame later) and whose later frames draw `body`.
#[cfg(test)]
fn themed<S: 'static>(state: S, mut body: impl FnMut(&mut egui::Ui, &mut S) + 'static) -> egui_kittest::Harness<'static, (bool, S)> {
    egui_kittest::Harness::builder().build_ui_state(
        move |ui, (installed, state): &mut (bool, S)| {
            if !std::mem::replace(installed, true) {
                crate::theme::install(ui.ctx(), crate::theme::ThemePref::Light);
                ui.ctx().request_repaint();
                return;
            }
            body(ui, state);
        },
        (false, state),
    )
}

/// A harness `size` big on the sidebar's ground, in `pref`'s theme, at
/// twice the pixels, that draws `body` once the theme's fonts are in: the
/// kit's snapshot scenes.
#[cfg(test)]
fn canvas(size: egui::Vec2, pref: crate::theme::ThemePref, mut body: impl FnMut(&mut egui::Ui) + 'static) -> egui_kittest::Harness<'static, bool> {
    let dark = matches!(pref, crate::theme::ThemePref::Dark);
    egui_kittest::Harness::builder()
        .with_size(size)
        .with_pixels_per_point(2.0)
        .with_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light })
        .build_ui_state(
            move |ui, installed: &mut bool| {
                if !std::mem::replace(installed, true) {
                    crate::theme::install(ui.ctx(), pref);
                    ui.ctx().request_repaint();
                    return;
                }
                let ground = crate::theme::Tokens::of(ui).sidebar;
                ui.ctx().layer_painter(egui::LayerId::background()).rect_filled(egui::Rect::EVERYTHING, 0.0, ground);
                body(ui);
            },
            false,
        )
}
