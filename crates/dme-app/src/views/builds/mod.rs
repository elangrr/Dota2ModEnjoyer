mod state;

use dme_core::builds::{Build, Builds, GameTexts, NeutralBuild, Talent};
use dme_core::catalog::{Catalog, Hero};
use dme_core::draft::{HeroMatchup, Numbers, Rank, Role};
use eframe::egui::text::LayoutJob;
use eframe::egui::{self, Align2, Color32, CornerRadius, CursorIcon, FontId, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

pub use self::state::Chosen;
pub(in crate::views) use self::state::with_spaces;
use self::state::{
    CORE_GAP, CachedPoint, CachedRole, CachedTalentRow, GAP, ITEM, OwnedCore, OwnedNeutralTier, build_summary, drawn, fitted, fitted_with_gap, good_vs_summary, in_its_place, item_words,
    neutral_tier_rows, neutral_words, other_words, point_of, pro_words, row_stack_height, talent_words, tier_words, wrap_item_rows, wrap_item_rows_with_gap,
};
use super::tiles;
use super::widgets::{self, Asked, Fetched, LINE_HIGH, Line, RANKS_WIDE, SOURCE_PAGE};
use super::{dim, hero_name_of, title_bar};
use crate::lang::{signed, words};
use crate::pictures::Pictures;
use crate::theme;
use crate::worker::Failure;

const LABEL: f32 = 116.0;
const UNDER: f32 = 15.0;
const POINT: f32 = 30.0;
const OVER: f32 = 13.0;
const TALENT: f32 = 22.0;
const BETWEEN_TALENTS: f32 = 3.0;
const GROWS: f32 = 244.0;
const STAYS: f32 = 92.0;
const NEUTRAL_GROWS: f32 = 40.0;
const NEUTRAL_STAYS: f32 = 12.0;
const TIER_WIDE: f32 = 40.0;
const MOST_LARGER: f32 = 1.75;
const SCROLL_BAR: f32 = 14.0;

pub struct View<'a> {
    pub catalog: &'a Catalog,
    pub pictures: &'a mut Pictures,
    pub chosen: &'a mut Chosen,
    pub builds: Option<&'a Builds>,
    pub fetching: bool,
    pub failure: Option<&'a Failure>,
    pub texts: Option<&'a GameTexts>,
    pub numbers: Option<&'a Numbers>,
    pub rank: Rank,
    pub enemies: &'a [String],
    pub lane_partner: Option<&'a str>,
    pub lane_opponents: &'a [(String, Role)],
    pub shop_builds: bool,
    pub shop_builds_synced: bool,
    pub shop_builds_role: Option<Role>,
    pub drafted_heroes: &'a [String],
    pub pool_heroes: &'a [String],
    pub now: u64,
}

#[derive(Default)]
pub struct Answer {
    pub rank: Option<Rank>,
    pub shop_builds: Option<bool>,
    pub try_again: bool,
    pub copy_details: bool,
    pub open_source: bool,
    pub back_to_draft: bool,
    pub copy_build: Option<String>,
}

pub fn show(ui: &mut Ui, view: View<'_>) -> Answer {
    let View {
        catalog,
        pictures,
        chosen,
        builds,
        fetching,
        failure,
        texts,
        numbers,
        rank,
        enemies,
        lane_partner,
        lane_opponents,
        shop_builds,
        shop_builds_synced,
        shop_builds_role,
        drafted_heroes,
        pool_heroes,
        now,
    } = view;
    let mut answer = Answer::default();
    let wide_bar = ui.available_width() >= 900.0;
    title_bar(ui, tr!(BuildsTitle), Some(tr!(BuildsNote)), Some((&mut chosen.search, tr!(HeroNameHint))), |ui| {
        let rank_name = words::rank(rank);
        let label = match (shop_builds, wide_bar, shop_builds_synced) {
            (true, true, true) => tr!(DefaultGuideRankSynced, rank = rank_name),
            (true, true, false) => tr!(DefaultGuideRankPending, rank = rank_name),
            (true, false, _) => tr!(ShopBuildsOn).to_string(),
            (false, _, _) => tr!(ShopBuildsShort).to_string(),
        };
        let tip = if shop_builds {
            let role_label = shop_builds_role.map_or_else(|| tr!(MostPlayedRoleLabel), words::role);
            if shop_builds_synced {
                tr!(ShopBuildsSyncedTip, rank = rank_name, role = role_label)
            } else {
                tr!(ShopBuildsPendingTip, rank = rank_name, role = role_label)
            }
        } else {
            tr!(ShopBuildsHint).to_string()
        };
        let button = if shop_builds {
            let (ink, border, fill_base) = if shop_builds_synced {
                (theme::good(), theme::good(), theme::good())
            } else {
                (theme::accent_text(), theme::accent(), theme::accent())
            };
            egui::Button::new(egui::RichText::new(label).color(ink).strong())
                .fill(fill_base.gamma_multiply(if theme::is_day() { 0.14 } else { 0.22 }))
                .stroke(Stroke::new(1.0, border))
        } else {
            egui::Button::new(label)
        };
        if ui.add(button).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip).clicked() {
            answer.shop_builds = Some(!shop_builds);
        }
    });

    if !chosen.search.trim().is_empty() {
        fitting(ui, catalog, pictures, chosen);
        return answer;
    }
    let Some(hero) = chosen.hero.as_deref().and_then(|id| catalog.any_hero(id)) else {
        nobody(ui, catalog, pictures, chosen, drafted_heroes, pool_heroes);
        return answer;
    };
    let Some(builds) = builds else {
        chosen.clear_cache();
        match widgets::waiting(ui, fetching, failure, Fetched::Builds, "") {
            Some(Asked::Again) => answer.try_again = true,
            Some(Asked::CopyDetails) => answer.copy_details = true,
            None => {}
        }
        return answer;
    };
    let Some(texts) = texts else {
        chosen.clear_cache();
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.2).clamp(0.0, 60.0));
            ui.spinner();
            ui.label(dim(tr!(ReadingFiles)));
        });
        return answer;
    };

    let cached = chosen.cached(catalog, &hero.id, builds, texts, numbers, rank, enemies, lane_partner, lane_opponents);
    let role = cached.shown_role;
    let asked = chosen.role.or(role);
    let copy_clicked = head(ui, pictures, hero, asked, role, &cached.role_pills, cached.build.is_some(), rank, chosen, &mut answer);
    if copy_clicked
        && let Some(build) = cached.build.as_ref()
    {
        answer.copy_build = Some(build_summary(&hero.name, rank, build.role, &builds.patch, &cached, texts));
    }
    if !enemies.is_empty() || chosen.from_draft {
        ui.add_space(4.0);
        matchup_bar(ui, catalog, pictures, enemies, lane_partner, lane_opponents, cached.matchup.as_ref(), &mut answer);
    }
    let Some(build) = cached.build.as_ref() else {
        ui.add_space(8.0);
        ui.label(dim(tr!(NoBuild, hero = hero.name)));
        return answer;
    };

    let own = texts.talents(&hero.id);
    let (grows, stays) = if cached.neutrals.is_some() { (GROWS + NEUTRAL_GROWS, STAYS + NEUTRAL_STAYS) } else { (GROWS, STAYS) };
    let larger = ((ui.available_height() - stays) / grows).clamp(1.0, MOST_LARGER);
    let item = (ITEM * larger).round();
    let line = item.y + under(item);
    let content_wide = (ui.available_width() - LABEL - SCROLL_BAR).max(120.0);

    egui::ScrollArea::vertical().id_salt("build").auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = (5.0 * larger).round();
        ui.add_space(2.0);

        let start_rows = wrap_item_rows(&cached.start, item, content_wide, |b| b.bought.copies);
        let start_high = row_stack_height(line, start_rows.len());
        part_styled(ui, tr!(PartStart), &cached.start_note, true, start_high, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = GAP;
                for row in &start_rows {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = GAP;
                        for &idx in row {
                            let entry = &cached.start[idx];
                            let shown = Shown {
                                picture: &entry.picture,
                                copies: entry.bought.copies,
                                corner: None,
                                under: &entry.under,
                                ink: theme::text_dim(),
                                face: None,
                                extra_faces: 0,
                                highlight_good: false,
                            };
                            if let Some(tile) = item_tile(ui, pictures, item, &shown, false) {
                                tile.on_hover_ui(|ui| {
                                    said_item(
                                        ui,
                                        &texts.item_name(&entry.bought.item),
                                        texts.item_cost(&entry.bought.item),
                                        entry.bought.copies,
                                        None,
                                        &item_words(build, &entry.bought),
                                    );
                                });
                            }
                        }
                    });
                }
            });
        });

        let core_item = fitted_with_gap(item, cached.core.len(), content_wide, CORE_GAP);
        let core_line = core_item.y + under(core_item);
        let core_rows = wrap_item_rows_with_gap(&cached.core, core_item, content_wide, CORE_GAP, |_| 1);
        let core_high = row_stack_height(core_line.max(line), core_rows.len());
        part(ui, tr!(PartCore), tr!(PartCoreNote), core_high, |ui| {
            if cached.core.is_empty() {
                ui.label(dim(tr!(NoCore)).small());
                return;
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = GAP;
                for row in &core_rows {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (pos, &idx) in row.iter().enumerate() {
                            if pos > 0 {
                                let (chev_rect, _) = ui.allocate_exact_size(vec2(6.0, core_item.y + under(core_item)), Sense::hover());
                                if ui.is_rect_visible(chev_rect) {
                                    let cy = chev_rect.top() + core_item.y / 2.0;
                                    let cx = chev_rect.center().x;
                                    let stroke = Stroke::new(1.5, theme::text_dim().gamma_multiply(0.65));
                                    ui.painter().add(egui::Shape::line(vec![pos2(cx - 2.0, cy - 3.5), pos2(cx + 2.0, cy), pos2(cx - 2.0, cy + 3.5)], stroke));
                                }
                            }
                            let one = &cached.core[idx];
                            let shown = Shown {
                                picture: &one.picture,
                                copies: 1,
                                corner: Some(&one.corner),
                                under: &one.under,
                                ink: theme::text_dim(),
                                face: None,
                                extra_faces: 0,
                                highlight_good: false,
                            };
                            if let Some(tile) = item_tile(ui, pictures, core_item, &shown, false) {
                                match &one.entry {
                                    OwnedCore::Ours(bought) => tile.on_hover_ui(|ui| {
                                        said_item(ui, &texts.item_name(&bought.item), texts.item_cost(&bought.item), 1, None, &item_words(build, bought));
                                    }),
                                    OwnedCore::Pros(pro) => tile.on_hover_ui(|ui| {
                                        said_item(ui, &texts.item_name(&pro.item), texts.item_cost(&pro.item), 1, None, &pro_words(&hero.name, build, pro, cached.pros));
                                    }),
                                };
                            }
                        }
                    });
                }
            });
        });

        let other_high = line + 10.0;
        part(ui, tr!(PartOther), if enemies.is_empty() { tr!(PartOtherNote) } else { tr!(PartOtherDraft) }, other_high, |ui| {
            if cached.others.is_empty() {
                ui.label(dim(tr!(NoOther)).small());
                return;
            }
            ui.allocate_ui_with_layout(vec2(content_wide, other_high), egui::Layout::top_down(egui::Align::LEFT), |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt("other items")
                    .max_width(content_wide)
                    .max_height(other_high)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = GAP;
                            for entry in &cached.others {
                                let countered = !entry.other.against.is_empty();
                                let ink = if countered { theme::good() } else { theme::text_dim() };
                                let shown = Shown {
                                    picture: &entry.picture,
                                    copies: 1,
                                    corner: None,
                                    under: &entry.under,
                                    ink,
                                    face: entry.face.as_deref(),
                                    extra_faces: entry.other.against.len().saturating_sub(1),
                                    highlight_good: countered,
                                };
                                if let Some(tile) = item_tile(ui, pictures, item, &shown, true) {
                                    tile.on_hover_ui(|ui| {
                                        let usually = builds.bought_against(&entry.other.item.item);
                                        let lead = good_vs_summary(&entry.other, catalog);
                                        said_item(
                                            ui,
                                            &texts.item_name(&entry.other.item.item),
                                            texts.item_cost(&entry.other.item.item),
                                            1,
                                            lead.as_deref(),
                                            &other_words(build, &entry.other, &usually, catalog),
                                        );
                                    });
                                }
                            }
                        });
                    });
            });
        });

        if let Some((neutral, tiers)) = &cached.neutrals {
            let note = match neutral.role {
                Some(_) => tr!(NeutralNote, players = neutral.players, patch = builds.neutral_patch),
                None => tr!(NeutralNoteAny, players = neutral.players, patch = builds.neutral_patch),
            };
            let tier_wide = tiers.iter().map(|tier| ui.painter().layout_no_wrap(tier.tier_label.clone(), theme::heavy(12.0), theme::accent_text()).size().x).fold(TIER_WIDE, f32::max);
            let groups = neutral_tier_rows(tiers, tier_wide, content_wide);
            let neutral_high = row_stack_height(line, groups.len());
            part(ui, tr!(PartNeutral), &note, neutral_high, |ui| {
                neutral_line(ui, pictures, texts, item, tier_wide, content_wide, &hero.name, neutral, tiers, &groups, &builds.neutral_patch);
            });
        }

        let skills_high = (POINT * larger).round() + OVER + if cached.fallback_order_role.is_some() { 18.0 } else { 0.0 };
        part(ui, tr!(PartSkills), tr!(PartSkillsNote), skills_high, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.horizontal(|ui| {
                    points(ui, pictures, texts, own, &cached.points, larger);
                });
                if let Some(fb_role) = cached.fallback_order_role {
                    ui.label(dim(tr!(ShowingFallbackOrder, role = words::role(fb_role))).small());
                }
            });
        });
        if !cached.talent_rows.is_empty() {
            let high = (TALENT * larger).round();
            let note = if cached.counted_talents { tr!(TalentsCounted) } else { tr!(TalentsNotCounted) };
            part(ui, tr!(PartTalents), note, 4.0 * high + 3.0 * BETWEEN_TALENTS, |ui| talents(ui, &cached.talent_rows, build, high, cached.counted_talents));
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(dim(&cached.matches_label).small());
            let source = match builds.pro_source.trim() {
                "" => builds.source.clone(),
                pros => tr!(SourcesAnd, first = builds.source, second = pros),
            };
            let mut from = match builds.sampled {
                0 => String::new(),
                sampled => tr!(FromSampled, count = with_spaces(sampled)),
            };
            if builds.pro_matches > 0 {
                from.push_str(&tr!(FromPros, count = with_spaces(builds.pro_matches), source = builds.pro_source));
            }
            if builds.neutral_matches > 0 {
                from.push_str(&tr!(FromNeutrals, count = with_spaces(builds.neutral_matches), patch = builds.neutral_patch, source = builds.neutral_source));
            }
            ui.horizontal(|ui| {
                let click = widgets::credit_bar(ui, &source, &builds.patch, builds.age_in_days(now), &format!("{from}{}", tr!(Opens, address = SOURCE_PAGE)), fetching);
                answer.open_source |= click.open_source;
                if click.refresh {
                    chosen.refresh_requested = true;
                }
            });
        });
    });
    answer
}

fn role_pill_width(ui: &Ui, pill: &CachedRole) -> f32 {
    let font = FontId::proportional(theme::SMALL + 0.5);
    let name_w = ui.painter().layout_no_wrap(words::role(pill.role).to_string(), font.clone(), theme::text()).size().x;
    let pct_w = ui.painter().layout_no_wrap(format!("{}%", pill.share_pct), font, theme::text_dim()).size().x;
    8.0 + 16.0 + 6.0 + name_w + 5.0 + pct_w + 9.0
}

fn role_pill(ui: &mut Ui, pictures: &mut Pictures, pill: &CachedRole, active: bool) -> egui::Response {
    let font = FontId::proportional(theme::SMALL + 0.5);
    let name_ink = if active { theme::accent_text() } else { theme::text() };
    let pct_ink = if active { theme::accent_text().gamma_multiply(0.85) } else { theme::text_dim() };
    let name_galley = ui.painter().layout_no_wrap(words::role(pill.role).to_string(), font.clone(), name_ink);
    let pct_galley = ui.painter().layout_no_wrap(format!("{}%", pill.share_pct), font, pct_ink);
    let wide = 8.0 + 16.0 + 6.0 + name_galley.size().x + 5.0 + pct_galley.size().x + 9.0;
    let (rect, response) = ui.allocate_exact_size(vec2(wide, LINE_HIGH), Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let round = CornerRadius::same(theme::ROUND);
        let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), 0.12);
        let fill = if active {
            theme::accent().gamma_multiply(if theme::is_day() { 0.16 } else { 0.24 })
        } else {
            theme::card().lerp_to_gamma(theme::card_hover(), lit)
        };
        let stroke = if active { theme::accent() } else { theme::line().lerp_to_gamma(theme::text_dim(), lit) };
        painter.rect_filled(rect, round, fill);
        painter.rect_stroke(rect, round, Stroke::new(1.0, stroke), StrokeKind::Inside);
        let icon_rect = Rect::from_center_size(pos2(rect.left() + 8.0 + 8.0, rect.center().y), vec2(16.0, 16.0));
        widgets::role_drawing(painter, pictures, pill.role, icon_rect, name_ink);
        let name_x = icon_rect.right() + 6.0;
        let pct_x = name_x + name_galley.size().x + 5.0;
        painter.galley(pos2(name_x, rect.center().y - name_galley.size().y / 2.0), name_galley, name_ink);
        painter.galley(pos2(pct_x, rect.center().y - pct_galley.size().y / 2.0), pct_galley, pct_ink);
    }
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr!(RoleHint))
}

fn copy_build_button(ui: &mut Ui, compact: bool) -> bool {
    if !compact {
        return ui
            .add(egui::Button::new(tr!(CopyBuild)))
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(tr!(CopyBuildHint))
            .clicked();
    }
    let (rect, response) = ui.allocate_exact_size(vec2(LINE_HIGH, LINE_HIGH), Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let round = CornerRadius::same(theme::ROUND);
        let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), 0.12);
        painter.rect_filled(rect, round, theme::card().lerp_to_gamma(theme::card_hover(), lit));
        painter.rect_stroke(rect, round, Stroke::new(1.0, theme::line().lerp_to_gamma(theme::text_dim(), lit)), StrokeKind::Inside);
        let ink = if response.hovered() { theme::text() } else { theme::text_dim() };
        let back = Rect::from_min_size(rect.center() + vec2(-5.5, -6.5), vec2(8.5, 10.5));
        let front = Rect::from_min_size(rect.center() + vec2(-2.5, -3.5), vec2(8.5, 10.5));
        painter.rect_stroke(back, CornerRadius::same(2), Stroke::new(1.3, ink.gamma_multiply(0.7)), StrokeKind::Middle);
        painter.rect_filled(front, CornerRadius::same(2), theme::card().lerp_to_gamma(theme::card_hover(), lit));
        painter.rect_stroke(front, CornerRadius::same(2), Stroke::new(1.4, ink), StrokeKind::Middle);
    }
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr!(CopyBuildHint)).clicked()
}

#[allow(clippy::too_many_arguments)]
fn head(
    ui: &mut Ui,
    pictures: &mut Pictures,
    hero: &Hero,
    asked: Option<Role>,
    shown: Option<Role>,
    role_pills: &[CachedRole],
    has_build: bool,
    rank: Rank,
    chosen: &mut Chosen,
    answer: &mut Answer,
) -> bool {
    let avail = ui.available_width().max(0.0);
    let compact_copy = avail < 860.0;
    let name_w = ui.painter().layout_no_wrap(hero.name.clone(), theme::heavy(22.0), theme::text()).size().x;
    let pills_w: f32 = role_pills.iter().map(|p| role_pill_width(ui, p) + 6.0).sum();
    let copy_w = if !has_build {
        0.0
    } else if compact_copy {
        LINE_HIGH + 8.0
    } else {
        ui.painter().layout_no_wrap(tr!(CopyBuild).to_string(), FontId::proportional(theme::BODY), theme::text()).size().x + 36.0
    };
    let one_row_w = 78.0 + 8.0 + name_w + 14.0 + pills_w + RANKS_WIDE + 8.0 + copy_w;
    let mut copy_clicked = false;

    let mut show_controls = |ui: &mut Ui, chosen: &mut Chosen, answer: &mut Answer, pictures: &mut Pictures, max_w: f32| {
        for pill in role_pills {
            let active = shown == Some(pill.role);
            if role_pill(ui, pictures, pill, active).clicked() && !active {
                chosen.role = Some(pill.role);
            }
        }
        if let Some(other) = widgets::dropdown(ui, pictures, rank, RANKS_WIDE.min(max_w), RANKS_WIDE, Some(tr!(RankHint)), true, Line::of_rank, Rank::ALL) {
            answer.rank = Some(other);
        }
        if has_build && copy_build_button(ui, compact_copy) {
            copy_clicked = true;
        }
    };

    if one_row_w + 8.0 <= avail {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (portrait, _) = ui.allocate_exact_size(vec2(78.0, 44.0), Sense::hover());
            tiles::fill_with(ui.painter(), pictures, hero.picture.as_deref(), portrait, 9, 1.0);
            ui.add_space(2.0);
            ui.label(theme::title(&hero.name, 22.0));
            ui.add_space(6.0);
            show_controls(ui, chosen, answer, pictures, avail);
        });
    } else {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (portrait, _) = ui.allocate_exact_size(vec2(78.0, 44.0), Sense::hover());
            tiles::fill_with(ui.painter(), pictures, hero.picture.as_deref(), portrait, 9, 1.0);
            ui.add(egui::Label::new(theme::title(&hero.name, 22.0)).truncate());
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            show_controls(ui, chosen, answer, pictures, avail);
        });
    }
    if let Some(said) = asked.zip(shown).and_then(|(asked, shown)| in_its_place(&hero.name, asked, shown)) {
        ui.add_space(2.0);
        ui.add(egui::Label::new(egui::RichText::new(said).color(theme::text_dim()).size(12.0)).wrap());
    }
    copy_clicked
}

fn matchup_delta_color(delta: f32) -> Color32 {
    if delta >= 0.5 {
        theme::good()
    } else if delta <= -0.5 {
        theme::bad()
    } else {
        theme::text_dim()
    }
}

#[allow(clippy::too_many_arguments)]
fn matchup_bar(
    ui: &mut Ui,
    catalog: &Catalog,
    pictures: &mut Pictures,
    enemies: &[String],
    lane_partner: Option<&str>,
    lane_opponents: &[(String, Role)],
    matchup: Option<&HeroMatchup>,
    answer: &mut Answer,
) {
    let frame = egui::Frame::new()
        .fill(theme::card())
        .stroke(Stroke::new(1.0, theme::line()))
        .corner_radius(CornerRadius::same(theme::ROUND))
        .inner_margin(egui::Margin::symmetric(8, 5));
    frame.show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
            let back = ui
                .add(egui::Button::new(egui::RichText::new(format!("← {}", tr!(BackToDraft))).size(theme::SMALL + 0.5)).min_size(vec2(0.0, 22.0)))
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(tr!(BackToDraftHint));
            if back.clicked() {
                answer.back_to_draft = true;
            }

            let shown_enemies = enemies.len().min(5);
            if shown_enemies > 0 {
                const MINI: egui::Vec2 = vec2(24.0, 14.0);
                const STEP: f32 = 3.0;
                let strip_w = shown_enemies as f32 * MINI.x + shown_enemies.saturating_sub(1) as f32 * STEP;
                let (strip_rect, strip_resp) = ui.allocate_exact_size(vec2(strip_w, 22.0), Sense::hover());
                if ui.is_rect_visible(strip_rect) {
                    let y = strip_rect.center().y - MINI.y / 2.0;
                    for (idx, enemy_id) in enemies.iter().take(5).enumerate() {
                        let pic = catalog.any_hero(enemy_id).and_then(|h| h.picture.as_deref());
                        let room = Rect::from_min_size(pos2(strip_rect.left() + idx as f32 * (MINI.x + STEP), y), MINI);
                        tiles::fill_with(ui.painter(), pictures, pic, room, 3, 1.0);
                    }
                }
                let names_list: Vec<&str> = enemies.iter().take(5).map(|id| hero_name_of(catalog, id)).collect();
                strip_resp.on_hover_text(format!("{}: {}", tr!(TipVsEnemies), names_list.join(", ")));
            }

            if let Some(matchup) = matchup {
                if !enemies.is_empty() {
                    let mut job = LayoutJob::default();
                    let small = FontId::proportional(theme::SMALL + 0.5);
                    let bold = theme::heavy(theme::SMALL + 0.5);
                    job.append(&format!("{}: ", tr!(VsDraftLabel)), 0.0, egui::TextFormat::simple(small.clone(), theme::text_dim()));
                    job.append(&format!("{}%", signed(matchup.vs_enemies)), 0.0, egui::TextFormat::simple(bold.clone(), matchup_delta_color(matchup.vs_enemies)));
                    ui.add(egui::Label::new(job).sense(Sense::hover())).on_hover_ui(|ui| {
                        ui.set_max_width(340.0);
                        ui.label(egui::RichText::new(tr!(TipVsEnemies)).color(theme::text_dim()).strong().small());
                        if matchup.enemy_reasons.is_empty() {
                            ui.label(dim(format!("{}%", signed(matchup.vs_enemies))).small());
                        } else {
                            let line: Vec<String> = matchup
                                .enemy_reasons
                                .iter()
                                .map(|r| tr!(HeroPoints, hero = hero_name_of(catalog, &r.hero), points = signed(r.points)))
                                .collect();
                            ui.label(widgets::painted(&line.join(", "), FontId::proportional(theme::BODY), theme::text(), 340.0));
                        }
                    });
                }

                if let Some(lane_pts) = matchup.lane_points {
                    if !enemies.is_empty() {
                        ui.label(dim("·").small());
                    }
                    let lane_label = if !lane_opponents.is_empty() {
                        let names = lane_opponents.iter().map(|(id, _)| hero_name_of(catalog, id)).collect::<Vec<_>>().join(", ");
                        tr!(LaneVsLabel, names)
                    } else if let Some(partner) = lane_partner {
                        tr!(LaneWithLabel, name = hero_name_of(catalog, partner))
                    } else {
                        tr!(LaneShort).to_string()
                    };
                    let mut job = LayoutJob::default();
                    let small = FontId::proportional(theme::SMALL + 0.5);
                    let bold = theme::heavy(theme::SMALL + 0.5);
                    job.append(&format!("{lane_label}: "), 0.0, egui::TextFormat::simple(small, theme::text_dim()));
                    job.append(&format!("{}%", signed(lane_pts)), 0.0, egui::TextFormat::simple(bold, matchup_delta_color(lane_pts)));
                    ui.add(egui::Label::new(job).sense(Sense::hover())).on_hover_ui(|ui| {
                        ui.set_max_width(340.0);
                        let opp_lines: Vec<String> = matchup
                            .lane_reasons
                            .iter()
                            .filter(|r| !r.beside)
                            .map(|r| tr!(HeroPoints, hero = hero_name_of(catalog, &r.hero), points = signed(r.points)))
                            .collect();
                        let partner_lines: Vec<String> = matchup
                            .lane_reasons
                            .iter()
                            .filter(|r| r.beside)
                            .map(|r| tr!(HeroPoints, hero = hero_name_of(catalog, &r.hero), points = signed(r.points)))
                            .collect();
                        if !opp_lines.is_empty() {
                            ui.label(egui::RichText::new(tr!(TipVsEnemies)).color(theme::text_dim()).strong().small());
                            ui.label(widgets::painted(&opp_lines.join(", "), FontId::proportional(theme::BODY), theme::text(), 340.0));
                        }
                        if !partner_lines.is_empty() {
                            if !opp_lines.is_empty() {
                                ui.add_space(2.0);
                            }
                            ui.label(egui::RichText::new(tr!(TipWithAllies)).color(theme::text_dim()).strong().small());
                            ui.label(widgets::painted(&partner_lines.join(", "), FontId::proportional(theme::BODY), theme::text(), 340.0));
                        }
                        if opp_lines.is_empty() && partner_lines.is_empty() {
                            ui.label(dim(format!("{}%", signed(lane_pts))).small());
                        }
                    });
                }
            }
        });
    });
}

fn part(ui: &mut Ui, name: &str, note: &str, high: f32, add: impl FnOnce(&mut Ui)) {
    part_styled(ui, name, note, false, high, add);
}

fn part_styled(ui: &mut Ui, name: &str, note: &str, highlight_gold_line: bool, high: f32, add: impl FnOnce(&mut Ui)) {
    let label_w = LABEL - GAP;
    let note_job = if highlight_gold_line
        && let Some((first, second)) = note.split_once('\n')
    {
        let mut job = LayoutJob::default();
        job.wrap.max_width = label_w;
        job.append(first, 0.0, egui::TextFormat::simple(FontId::proportional(11.0), theme::text_dim()));
        job.append("\n", 0.0, egui::TextFormat::simple(FontId::proportional(11.0), theme::text_dim()));
        job.append(second, 0.0, egui::TextFormat::simple(theme::heavy(11.5), theme::warn()));
        job
    } else {
        LayoutJob::simple(note.to_string(), FontId::proportional(11.0), theme::text_dim(), label_w)
    };
    let note_galley = ui.painter().layout_job(note_job);
    let row_high = high.max(20.0 + note_galley.size().y + 4.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        let (rect, _) = ui.allocate_exact_size(vec2(label_w, row_high), Sense::hover());
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            let title = widgets::ellipsized_galley(painter, name, theme::heavy(14.0), theme::text(), rect.width(), 1);
            painter.galley(rect.left_top() + vec2(0.0, 1.0), title, theme::text());
            painter.galley(rect.left_top() + vec2(0.0, 20.0), note_galley, theme::text_dim());
        }
        add(ui);
    });
}

fn said(ui: &mut Ui, name: &str, words: &str) {
    ui.set_max_width(340.0);
    ui.label(theme::title(name, 15.0));
    ui.label(widgets::painted(words, FontId::proportional(theme::BODY), theme::text(), 340.0));
}

fn said_item(ui: &mut Ui, name: &str, unit_cost: Option<u32>, copies: u32, lead_good: Option<&str>, words: &str) {
    ui.set_max_width(340.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 2.0);
        ui.label(theme::title(name, 15.0));
        if let Some(cost) = unit_cost.filter(|&c| c > 0) {
            let gold_text = if copies > 1 {
                let total = u64::from(cost).saturating_mul(u64::from(copies));
                tr!(ItemGoldStack, unit = with_spaces(u64::from(cost)), count = copies, total = with_spaces(total))
            } else {
                tr!(ItemGold, cost = with_spaces(u64::from(cost)))
            };
            egui::Frame::new()
                .fill(theme::warn().gamma_multiply(if theme::is_day() { 0.14 } else { 0.18 }))
                .stroke(Stroke::new(1.0, theme::warn().gamma_multiply(0.5)))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(6, 1))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(gold_text).color(theme::warn()).strong().size(11.5));
                });
        }
    });
    if let Some(lead) = lead_good {
        ui.label(egui::RichText::new(lead).color(theme::good()).strong().size(theme::SMALL + 0.5));
    }
    ui.label(widgets::painted(words, FontId::proportional(theme::BODY), theme::text(), 340.0));
}

fn under(size: egui::Vec2) -> f32 {
    (UNDER + 3.0 * (size.y / ITEM.y - 1.0)).round()
}

struct Shown<'a> {
    picture: &'a str,
    copies: u32,
    corner: Option<&'a str>,
    under: &'a str,
    ink: Color32,
    face: Option<&'a str>,
    extra_faces: usize,
    highlight_good: bool,
}

fn item_tile(ui: &mut Ui, pictures: &mut Pictures, size: egui::Vec2, shown: &Shown<'_>, unbounded: bool) -> Option<egui::Response> {
    const ROUND: u8 = 6;
    let room = if unbounded { f32::INFINITY } else { (ui.available_width() - SCROLL_BAR).max(size.x) };
    let (count, how_many) = drawn(shown.copies, size, room)?;
    let wide = size.x * count as f32 + 2.0 * (count as f32 - 1.0);
    let (rect, response) = ui.allocate_exact_size(vec2(wide, size.y + under(size)), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let more = size.y / ITEM.y - 1.0;
        for copy in 0..count {
            let room = Rect::from_min_size(rect.min + vec2((size.x + 2.0) * copy as f32, 0.0), size);
            tiles::fill_with(painter, pictures, Some(shown.picture), room, ROUND, 1.0);
            if shown.highlight_good {
                painter.rect_stroke(room, CornerRadius::same(ROUND), Stroke::new(1.5, theme::good()), StrokeKind::Inside);
            }
        }
        if let Some(corner) = shown.corner.or(how_many.as_deref()) {
            let words = painter.layout_no_wrap(corner.to_string(), FontId::proportional(10.0 + 2.0 * more), Color32::WHITE);
            let plate = Rect::from_min_size(pos2(rect.right() - words.size().x - 6.0, rect.top() + size.y - words.size().y - 2.0), words.size() + vec2(6.0, 2.0));
            painter.rect_filled(plate, CornerRadius { nw: 5, ne: 0, sw: 0, se: ROUND }, Color32::from_black_alpha(200));
            painter.galley(plate.min + vec2(3.0, 1.0), words, Color32::WHITE);
        }
        if let Some(face) = shown.face {
            let room = Rect::from_min_size(rect.min, vec2((size.x * 0.52).round(), (size.x * 0.52 * 0.56).round()));
            tiles::fill_with(painter, pictures, Some(face), room, 4, 1.0);
            painter.rect_stroke(room, CornerRadius::same(4), Stroke::new(1.0, theme::good()), StrokeKind::Outside);
            if shown.extra_faces > 0 {
                let badge = painter.layout_no_wrap(format!("+{}", shown.extra_faces), theme::heavy(9.5), Color32::WHITE);
                let badge_w = badge.size().x + 5.0;
                let badge_h = room.height().max(badge.size().y + 2.0);
                let bx = (room.right() + 2.0).min(rect.right() - badge_w);
                let badge_rect = Rect::from_min_size(pos2(bx, room.top()), vec2(badge_w, badge_h));
                painter.rect_filled(badge_rect, CornerRadius::same(4), Color32::from_black_alpha(215));
                painter.rect_stroke(badge_rect, CornerRadius::same(4), Stroke::new(1.0, theme::good()), StrokeKind::Inside);
                painter.galley(badge_rect.center() - badge.size() / 2.0, badge, Color32::WHITE);
            }
        }
        painter.text(pos2(rect.center().x, rect.bottom() + 1.0), Align2::CENTER_BOTTOM, shown.under, theme::heavy(11.5 + 2.0 * more), shown.ink);
    }
    Some(response)
}

#[allow(clippy::too_many_arguments)]
fn neutral_line(
    ui: &mut Ui,
    pictures: &mut Pictures,
    texts: &GameTexts,
    base_size: egui::Vec2,
    tier_wide: f32,
    content_wide: f32,
    hero: &str,
    neutral: &NeutralBuild,
    tiers: &[OwnedNeutralTier],
    groups: &[Vec<usize>],
    patch: &str,
) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = GAP;
        for group in groups {
            let count: usize = group.iter().map(|&idx| tiers[idx].trinkets.len() + tiers[idx].enhancements.len().min(1)).sum();
            let room = (content_wide - group.len() as f32 * (tier_wide + GAP)).max(0.0);
            let size = fitted(base_size, count, room);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for &idx in group {
                    let tier = &tiers[idx];
                    let (rect, response) = ui.allocate_exact_size(vec2(tier_wide, size.y + under(size)), Sense::hover());
                    if ui.is_rect_visible(rect) {
                        let painter = ui.painter();
                        painter.text(pos2(rect.right(), rect.top() + 2.0), Align2::RIGHT_TOP, &tier.tier_label, theme::heavy(12.0), theme::accent_text());
                        painter.text(pos2(rect.right(), rect.top() + 18.0), Align2::RIGHT_TOP, &tier.minute_label, FontId::proportional(11.0), theme::text_dim());
                    }
                    response.on_hover_ui(|ui| said(ui, &tier.tier_label, &tier_words(hero, neutral, tier, patch)));
                    for entry in &tier.trinkets {
                        let shown = Shown { picture: &entry.picture, copies: 1, corner: None, under: &entry.under, ink: theme::text_dim(), face: None, extra_faces: 0, highlight_good: false };
                        if let Some(tile) = item_tile(ui, pictures, size, &shown, true) {
                            tile.on_hover_ui(|ui| said(ui, &texts.item_name(&entry.item), &neutral_words(hero, neutral, tier, entry.share, true, patch)));
                        }
                    }
                    if let Some(entry) = tier.enhancements.first() {
                        let shown = Shown { picture: &entry.picture, copies: 1, corner: None, under: &entry.under, ink: theme::text_dim(), face: None, extra_faces: 0, highlight_good: false };
                        if let Some(tile) = item_tile(ui, pictures, size, &shown, true) {
                            tile.on_hover_ui(|ui| said(ui, &texts.item_name(&entry.item), &neutral_words(hero, neutral, tier, entry.share, false, patch)));
                        }
                    }
                }
            });
        }
    });
}

fn points(ui: &mut Ui, pictures: &mut Pictures, texts: &GameTexts, own: &[Talent], points: &[CachedPoint], larger: f32) {
    if points.is_empty() {
        ui.label(dim(tr!(NoOrder)).small());
        return;
    }
    const BETWEEN: f32 = 3.0;
    let room = (ui.available_width() - SCROLL_BAR).max(0.0);
    let side = ((room + BETWEEN) / points.len() as f32 - BETWEEN).clamp(16.0, (POINT * larger).round()).floor();
    ui.spacing_mut().item_spacing.x = BETWEEN;
    for point in points {
        let (rect, response) = ui.allocate_exact_size(vec2(side, side + OVER), Sense::hover());
        let square = Rect::from_min_size(pos2(rect.left(), rect.top() + OVER), vec2(side, side));
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            painter.text(pos2(rect.center().x, rect.top()), Align2::CENTER_TOP, &point.level_label, FontId::proportional(10.5), theme::text_dim());
            match point.tier_label.as_deref() {
                Some(ring) => {
                    painter.rect_filled(square, CornerRadius::same(6), theme::accent().gamma_multiply(if theme::is_day() { 0.16 } else { 0.22 }));
                    painter.rect_stroke(square, CornerRadius::same(6), Stroke::new(1.0, theme::accent()), StrokeKind::Inside);
                    painter.text(square.center(), Align2::CENTER_CENTER, ring, theme::heavy((side * 0.42).max(9.0)), theme::accent_text());
                }
                None => tiles::fill_with(painter, pictures, point.picture.as_deref(), square, 6, 1.0),
            }
        }
        response.on_hover_ui(|ui| {
            let (what, _) = point_of(texts, own, &point.skill);
            ui.label(tr!(LevelPoint, level = point.level, what));
        });
    }
}

fn talents(ui: &mut Ui, rows: &[CachedTalentRow], build: &Build, high: f32, counted: bool) {
    const MIDDLE: f32 = 40.0;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = BETWEEN_TALENTS;
        let wide = (ui.available_width() - SCROLL_BAR).max(0.0);
        let side = ((wide - MIDDLE) / 2.0).max(100.0);
        let letters = 12.5 + 2.5 * (high / TALENT - 1.0);
        for row in rows {
            let (rect, _) = ui.allocate_exact_size(vec2(wide, high), Sense::hover());
            let boxes = [
                (&row.left, Rect::from_min_size(rect.min, vec2(side, high))),
                (&row.right, Rect::from_min_size(pos2(rect.right() - side, rect.top()), vec2(side, high))),
            ];
            for (place, (entry, room)) in boxes.into_iter().enumerate() {
                if ui.is_rect_visible(room) {
                    let painter = ui.painter();
                    let round = CornerRadius::same(7);
                    painter.rect_filled(room, round, if entry.more { theme::card_picked() } else { theme::card() });
                    painter.rect_stroke(room, round, if entry.more { Stroke::new(1.5, theme::accent()) } else { Stroke::new(1.0, theme::line()) }, StrokeKind::Inside);
                    let number = painter.layout_no_wrap(entry.badge.clone(), theme::heavy(letters - 0.5), if entry.more { theme::accent_text() } else { theme::text_dim() });
                    let number_left = room.right() - 9.0 - number.size().x;
                    painter.galley(pos2(number_left, room.center().y - number.size().y / 2.0), number, theme::text_dim());
                    let text = widgets::ellipsized_galley(painter, &entry.talent.text, FontId::proportional(letters), theme::text(), (number_left - 8.0 - room.left() - 9.0).max(20.0), 1);
                    painter.galley(pos2(room.left() + 9.0, room.center().y - text.size().y / 2.0), text, theme::text());
                }
                ui.interact(room, ui.make_persistent_id(("talent", row.tier, place)), Sense::hover()).on_hover_ui(|ui| {
                    let words = match (counted, entry.is_new) {
                        (false, _) => tr!(TalentNotCounted).to_string(),
                        (true, true) => tr!(NewTalent).to_string(),
                        (true, false) => talent_words(build, &entry.talent),
                    };
                    said(ui, &entry.talent.text, &words);
                });
            }
            if ui.is_rect_visible(rect) {
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, &row.level_label, theme::heavy(13.0), theme::accent_text());
            }
        }
    });
}

fn fitting(ui: &mut Ui, catalog: &Catalog, pictures: &mut Pictures, chosen: &mut Chosen) {
    let fitting = chosen.search_heroes(catalog);
    ui.horizontal(|ui| {
        ui.label(theme::title(tr!(HeroesThatFit), 16.0));
        ui.label(dim(if fitting.is_empty() { tr!(NoHeroNamed) } else { tr!(ClickForBuild) }).small());
    });
    if let Some(hero) = widgets::hero_search_tiles(ui, "fitting", pictures, &fitting, |_, _| {}) {
        chosen.set(&hero, None);
    }
}

fn nobody(ui: &mut Ui, catalog: &Catalog, pictures: &mut Pictures, chosen: &mut Chosen, drafted_heroes: &[String], pool_heroes: &[String]) {
    let drafted: Vec<&Hero> = drafted_heroes.iter().filter_map(|id| catalog.any_hero(id)).collect();
    let pool: Vec<&Hero> = pool_heroes.iter().filter_map(|id| catalog.any_hero(id)).collect();
    let has_chips = !drafted.is_empty() || !pool.is_empty();
    let top_space = if has_chips {
        (ui.available_height() * 0.10).clamp(12.0, 40.0)
    } else {
        (ui.available_height() * 0.25).clamp(0.0, 90.0)
    };
    egui::ScrollArea::vertical().id_salt("builds empty").auto_shrink(false).show(ui, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(top_space);
            ui.label(theme::title(tr!(WhoseBuild), 20.0));
            ui.add_space(4.0);
            ui.add(egui::Label::new(dim(tr!(WhoseBuildHow))).wrap());
        });
        if !drafted.is_empty() {
            ui.add_space(16.0);
            ui.label(egui::RichText::new(tr!(FromYourDraft)).color(theme::text_dim()).strong().small());
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
                for hero in &drafted {
                    if widgets::chip(ui, pictures, hero.picture.as_deref(), &hero.name, false).clicked() {
                        chosen.set_from_draft(&hero.id, None, false);
                    }
                }
            });
        }
        if !pool.is_empty() {
            ui.add_space(14.0);
            ui.label(egui::RichText::new(tr!(FromYourPool)).color(theme::text_dim()).strong().small());
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
                for hero in &pool {
                    if widgets::chip(ui, pictures, hero.picture.as_deref(), &hero.name, false).clicked() {
                        chosen.set(&hero.id, None);
                    }
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang;

    fn test_builds_fixture() -> (Catalog, Builds, GameTexts, Numbers) {
        let hero_ids = ["axe", "lina", "zeus", "pa", "cm", "lion"];
        let heroes: Vec<Hero> = hero_ids
            .iter()
            .map(|id| Hero {
                id: (*id).to_string(),
                name: format!("Hero {}", id.to_uppercase()),
                aliases: Vec::new(),
                attribute: None,
                picture: None,
                sets: Vec::new(),
                slots: Vec::new(),
            })
            .collect();
        let mut catalog = Catalog { heroes, ..Catalog::default() };
        catalog.rebuild_indexes();

        let file = r#"{
            "format":2,"made":1000,"source":"STRATZ","patch":"7.42a","sampled":5000,
            "items":["item_tango","item_branches","item_power_treads","item_blink","item_blade_mail","item_black_king_bar","item_aghanims_shard","item_monkey_king_bar"],
            "skills":["special_bonus_a","special_bonus_b","special_bonus_c","special_bonus_d","axe_counter_helix","axe_berserkers_call","axe_battle_hunger","axe_culling_blade"],
            "heroes":{"axe":[
                {"role":2,"pair":3,"matches":1200,"start":[[0,1,1000,550],[1,3,900,500]],"items":[[2,8,1000,540],[3,13,950,520],[4,17,850,470],[5,24,700,390],[7,28,220,125]],"talents":[[0,900,500],[1,300,140],[2,800,440],[3,400,200]]},
                {"role":3,"pair":3,"matches":500,"start":[[0,1,400,210]],"items":[[3,16,350,180]],"talents":[]},
                {"role":4,"pair":3,"matches":300,"start":[[0,1,240,120]],"items":[[3,18,210,110]],"talents":[]}
            ]},
            "orders":{"axe":[[4,120,[4,5,4,6,4,7,4,5,5,0,5,7,6,6,2]]]},
            "against":{"lina":[[7,240]],"pa":[[7,360]],"zeus":[[7,180]]}
        }"#;
        let builds = Builds::parse(file.as_bytes()).unwrap();
        let items_txt = br#""DOTAAbilities" {
            "item_tango" { "ItemCost" "90" }
            "item_branches" { "ItemCost" "50" }
            "item_power_treads" { "ItemCost" "1400" }
            "item_blink" { "ItemCost" "2250" }
            "item_blade_mail" { "ItemCost" "2100" }
            "item_black_king_bar" { "ItemCost" "4050" }
            "item_monkey_king_bar" { "ItemCost" "4700" }
        }"#;
        let heroes_txt = br#""DOTAHeroes" { "npc_dota_hero_axe" {
            "Ability10" "special_bonus_a" "Ability11" "special_bonus_b"
            "Ability12" "special_bonus_c" "Ability13" "special_bonus_d"
        } }"#;
        let texts = GameTexts::from_files(dme_core::names::Names::default(), &[], items_txt, heroes_txt);

        let n = hero_ids.len();
        let played_row = vec![500u64; n];
        let won_row = vec![265u64; n];
        let drawn_row = vec![50u64; n];
        let mut against = vec![vec![0i16; n]; n];
        let mut with = vec![vec![0i16; n]; n];
        for i in 0..n {
            for j in 0..n {
                if i != j {
                    against[i][j] = 16;
                    with[i][j] = 10;
                }
            }
        }
        let rank_val = serde_json::json!({ "played": vec![played_row.clone(); 5], "won": vec![won_row.clone(); 5] });
        let pair_val = serde_json::json!({ "against": against, "with": with });
        let lane_val = serde_json::json!({
            "played": vec![played_row; 5],
            "won": vec![won_row; 5],
            "drawn": vec![drawn_row; 5],
            "against": vec![against; 5],
            "with": vec![with; 5],
        });
        let num_json = serde_json::json!({
            "format": 1,
            "made": 1000,
            "source": "STRATZ",
            "patch": "7.42a",
            "heroes": hero_ids,
            "ranks": vec![rank_val; 8],
            "pairs": vec![pair_val; 4],
            "lanes": vec![lane_val; 4],
        });
        let numbers = Numbers::parse(num_json.to_string().as_bytes()).unwrap();
        (catalog, builds, texts, numbers)
    }

    #[test]
    fn builds_view_renders_matchup_bar_role_pills_and_empty_chips_cleanly_at_narrow_and_wide_windows() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        theme::apply(&ctx, theme::Theme::Night);
        let (catalog, builds, texts, numbers) = test_builds_fixture();
        let enemies = vec!["pa".to_string(), "lina".to_string(), "zeus".to_string(), "cm".to_string(), "lion".to_string()];
        let lane_opponents = vec![("pa".to_string(), Role::Carry), ("cm".to_string(), Role::HardSupport)];
        let drafted = vec!["axe".to_string(), "lina".to_string(), "pa".to_string()];
        let pool = vec!["axe".to_string(), "zeus".to_string()];

        for (panel_w, panel_h) in [(652.0_f32, 560.0_f32), (1172.0, 820.0)] {
            for synced in [false, true] {
                let mut pictures = Pictures::new(&ctx);
                let mut chosen = Chosen::default();
                chosen.set_from_draft("axe", Some(Role::Offlane), false);
                let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(panel_w, panel_h));
                let mut overflow = 0.0_f32;
                let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
                        let right_limit = ui.max_rect().right();
                        let _ = show(
                            ui,
                            View {
                                catalog: &catalog,
                                pictures: &mut pictures,
                                chosen: &mut chosen,
                                builds: Some(&builds),
                                fetching: false,
                                failure: None,
                                texts: Some(&texts),
                                numbers: Some(&numbers),
                                rank: Rank::Immortal,
                                enemies: &enemies,
                                lane_partner: Some("lion"),
                                lane_opponents: &lane_opponents,
                                shop_builds: true,
                                shop_builds_synced: synced,
                                shop_builds_role: Some(Role::Offlane),
                                drafted_heroes: &drafted,
                                pool_heroes: &pool,
                                now: 1060,
                            },
                        );
                        overflow = ui.min_rect().right() - right_limit;
                    });
                });
                out.textures_delta.clear();
                assert!(overflow <= 0.5, "Builds page overflowed at {panel_w}x{panel_h}, synced={synced}: {overflow}px");
            }

            let mut pictures = Pictures::new(&ctx);
            let mut empty = Chosen::default();
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(panel_w, panel_h));
            let mut overflow = 0.0_f32;
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
                    let right_limit = ui.max_rect().right();
                    let _ = show(
                        ui,
                        View {
                            catalog: &catalog,
                            pictures: &mut pictures,
                            chosen: &mut empty,
                            builds: Some(&builds),
                            fetching: false,
                            failure: None,
                            texts: Some(&texts),
                            numbers: Some(&numbers),
                            rank: Rank::Immortal,
                            enemies: &[],
                            lane_partner: None,
                            lane_opponents: &[],
                            shop_builds: false,
                            shop_builds_synced: false,
                            shop_builds_role: None,
                            drafted_heroes: &drafted,
                            pool_heroes: &pool,
                            now: 1060,
                        },
                    );
                    overflow = ui.min_rect().right() - right_limit;
                });
            });
            out.textures_delta.clear();
            assert!(overflow <= 0.5, "Empty Builds quick-pick overflowed at {panel_w}x{panel_h}: {overflow}px");
        }

        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1172.0, 560.0));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
                let body = FontId::proportional(theme::BODY);
                for language in lang::LANGUAGES {
                    let text = |key| lang::text_in(language, key);
                    let title_w = ui.painter().layout_no_wrap(text(lang::T::BuildsTitle).to_string(), theme::heavy(22.0), theme::text()).size().x;
                    let on_short_w = ui.painter().layout_no_wrap(text(lang::T::ShopBuildsOn).to_string(), body.clone(), theme::text()).size().x + 28.0;
                    let synced_label = lang::fill_in(language, text(lang::T::DefaultGuideRankSynced), &[("rank", &text(lang::T::Immortal))]);
                    let on_wide_w = ui.painter().layout_no_wrap(synced_label, body.clone(), theme::text()).size().x + 28.0;
                    assert!(title_w + 8.0 + 20.0 + 8.0 + 220.0 + 8.0 + on_short_w <= 652.0, "Builds narrow title bar overflow in {}", language.code);
                    assert!(title_w + 8.0 + 20.0 + 8.0 + 220.0 + 8.0 + on_wide_w <= 1172.0, "Builds wide title bar overflow in {}", language.code);
                }
                for ch in ['←', '→', '✓', '×', '·'] {
                    let g = ui.painter().layout_no_wrap(ch.to_string(), body.clone(), theme::text());
                    assert!(g.size().x > 0.0 && g.size().y > 0.0, "missing glyph {ch:?}");
                }
            });
        });
        out.textures_delta.clear();
    }
}
