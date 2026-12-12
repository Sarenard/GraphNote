use egui::{
    Align, Align2, Button, Color32, Context, CursorIcon, FontId, Id, Key, Layout, Modal, Modifiers,
    Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, Vec2,
    WidgetInfo, WidgetType, epaint::CubicBezierShape, pos2, text::LayoutJob, vec2,
};

use crate::document::history::{EditHistory, INITIAL_REVISION, RevisionId};

use super::{
    NotesGraph,
    theme::{ACCENT, Palette},
};

const CARD: Vec2 = vec2(172.0, 40.0);
const LEAF_STEP: f32 = 202.0;
const LEVEL_STEP: f32 = 81.0;
const PADDING: f32 = 24.0;

pub(super) struct HistoryGraph {
    tree: TreeLayout,
    selected: RevisionId,
    view: Option<View>,
    rename: Option<RenameDraft>,
    pending_void: Option<VoidHistory>,
}

enum Action {
    Browse,
    Renamed,
    Close,
    Restore(RevisionId),
    Void(VoidHistory),
}

#[derive(Clone, Copy)]
enum VoidHistory {
    All,
    ParallelBranches,
}

struct RenameDraft {
    name: String,
    autofocus: bool,
}

impl HistoryGraph {
    pub(super) fn new(edits: &EditHistory) -> Self {
        Self {
            tree: TreeLayout::new(edits),
            selected: edits.current(),
            view: None,
            rename: None,
            pending_void: None,
        }
    }

    fn show(&mut self, ctx: &Context, edits: &mut EditHistory, palette: Palette) -> Action {
        if self.rename.is_some()
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.rename = None;
        }
        let size = ctx.content_rect().size();
        let dialog = Modal::new(Id::new("history_graph")).show(ctx, |ui| {
            ui.set_width((size.x - 42.0).clamp(1.0, 1240.0));
            let closed = ui
                .horizontal(|ui| {
                    ui.heading("Arbre de l’historique");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.button("Fermer").clicked()
                    })
                    .inner
                })
                .inner;
            if closed {
                return Action::Close;
            }
            if let Some(choice) = self.pending_void {
                ui.label(match choice {
                    VoidHistory::All => "Supprimer définitivement toutes les révisions de ce fichier ? Son contenu actuel sera conservé.",
                    VoidHistory::ParallelBranches => "Supprimer définitivement les branches alternatives ? La révision active, ses ancêtres et la suite accessible par Ctrl+Y seront conservés.",
                });
                return ui.horizontal(|ui| {
                    if ui.button("Supprimer").clicked() {
                        Action::Void(choice)
                    } else {
                        if ui.button("Annuler").clicked() {
                            self.pending_void = None;
                        }
                        Action::Browse
                    }
                }).inner;
            }

            let mut factor = 1.0;
            ui.horizontal_wrapped(|ui| {
                if ui.button("Tout afficher").clicked() {
                    self.view = None;
                }
                if ui.button("Centrer sur la sélection").clicked() {
                    self.view = Some(View {
                        center: self.tree.centers[self.selected],
                        zoom: 1.0,
                    });
                }
                if ui.button("−").on_hover_text("Dézoomer").clicked() {
                    factor = 0.75;
                }
                if ui.button("+").on_hover_text("Zoomer").clicked() {
                    factor = 1.0 / 0.75;
                }
                ui.separator();
                if ui.add_enabled(
                    edits.revision_count() > 1 || edits.custom_name(INITIAL_REVISION).is_some(),
                    Button::new("void history"),
                ).clicked() {
                    self.pending_void = Some(VoidHistory::All);
                }
                if ui.add_enabled(
                    edits.has_parallel_branches(),
                    Button::new("void parallel branches"),
                ).clicked() {
                    self.pending_void = Some(VoidHistory::ParallelBranches);
                }
            });
            let height = (size.y - 164.0).clamp(40.0, 790.0);
            let restored = self.show_tree(ui, edits, palette, height, factor);
            if let Some(revision) = restored {
                return Action::Restore(revision);
            }

            ui.separator();
            self.show_revision_controls(ui, edits)
        });
        if dialog.should_close() {
            Action::Close
        } else {
            dialog.inner
        }
    }

    fn show_revision_controls(&mut self, ui: &mut Ui, edits: &mut EditHistory) -> Action {
        let revision = self.selected;
        let (action, canvas) = edits.describe(revision);
        if let Some(draft) = &mut self.rename {
            let (save, cancel) = ui
                .horizontal_wrapped(|ui| {
                    ui.label("Nom de la révision");
                    let field = ui.add(TextEdit::singleline(&mut draft.name).hint_text(action));
                    if std::mem::take(&mut draft.autofocus) {
                        field.request_focus();
                    }
                    let enter =
                        field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
                    (
                        ui.button("Enregistrer le nom").clicked() || enter,
                        ui.button("Annuler").clicked(),
                    )
                })
                .inner;
            if save {
                let changed = edits.rename(revision, &draft.name);
                self.rename = None;
                if changed {
                    return Action::Renamed;
                }
            } else if cancel {
                self.rename = None;
            }
            return Action::Browse;
        }

        ui.horizontal_wrapped(|ui| {
            let name = edits.custom_name(revision);
            let heading = if revision == INITIAL_REVISION {
                name.unwrap_or(action).to_owned()
            } else {
                format!("{revision} · {}", name.unwrap_or(action))
            };
            let details = match (name, canvas) {
                (Some(_), Some(canvas)) => format!("{action} · {canvas}"),
                (Some(_), None) => action.to_owned(),
                (None, canvas) => canvas.unwrap_or_default().to_owned(),
            };
            ui.add(egui::Label::new(egui::RichText::new(heading).strong()).truncate())
                .on_hover_text(details);
            if ui.button("Renommer…").clicked() {
                self.rename = Some(RenameDraft {
                    name: name.unwrap_or_default().to_owned(),
                    autofocus: true,
                });
            }
            if ui
                .add_enabled(
                    revision != edits.current(),
                    Button::new("Revenir à cette révision"),
                )
                .clicked()
            {
                Action::Restore(revision)
            } else {
                Action::Browse
            }
        })
        .inner
    }

    fn show_tree(
        &mut self,
        ui: &mut Ui,
        edits: &EditHistory,
        palette: Palette,
        height: f32,
        zoom_factor: f32,
    ) -> Option<RevisionId> {
        let (viewport, background) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::drag());
        let painter = ui.painter().with_clip_rect(viewport);
        painter.rect_filled(viewport, 6.0, palette.canvas);
        let fit = View::fit(self.tree.bounds, viewport);
        let mut view = self.view.unwrap_or(fit);
        if background.dragged() {
            view.center -= background.drag_delta() / view.zoom;
            self.view = Some(view);
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        let hover = ui
            .input(|input| input.pointer.hover_pos())
            .filter(|&p| viewport.contains(p));
        if let Some(pointer) = hover
            && ui.rect_contains_pointer(viewport)
        {
            let wheel =
                ui.input(|input| input.zoom_delta() * (input.smooth_scroll_delta.y * 0.005).exp());
            if wheel.is_finite() && wheel > 0.0 && wheel != 1.0 {
                view.zoom_at(wheel, pointer, viewport, fit.zoom);
                self.view = Some(view);
            }
        }
        if zoom_factor != 1.0 {
            view.zoom_at(zoom_factor, viewport.center(), viewport, fit.zoom);
            self.view = Some(view);
        }

        let [first, end] = self.tree.visible_levels(view, viewport);
        let project = |point| view.screen(point, viewport);
        let can_pick = view.zoom * CARD.y >= 7.0 && self.rename.is_none();
        let mut restored = None;
        // Draw edges one level above the viewport as well, so entering edges stay visible.
        for level in &self.tree.levels[first.saturating_sub(1)..end] {
            for &revision in level {
                let Some(parent) = self.tree.parents[revision] else {
                    continue;
                };
                let start = project(self.tree.centers[parent] + vec2(0.0, CARD.y * 0.5));
                let stop = project(self.tree.centers[revision] - vec2(0.0, CARD.y * 0.5));
                if viewport.intersects(Rect::from_two_pos(start, stop).expand(1.0)) {
                    let color = if self.tree.active_path[revision] {
                        ACCENT
                    } else {
                        palette.border
                    };
                    paint_edge(&painter, start, stop, color, view.zoom);
                }
            }
        }

        for level in &self.tree.levels[first..end] {
            for &revision in level {
                let bounds =
                    Rect::from_center_size(project(self.tree.centers[revision]), CARD * view.zoom);
                if !bounds.intersects(viewport) {
                    continue;
                }
                let (action, canvas) = edits.describe(revision);
                let name = edits.custom_name(revision).unwrap_or(action);
                let response = can_pick.then(|| {
                    // Egui derives tooltip IDs by appending an index to the background ID.
                    let node_id = ui.make_persistent_id(("history_graph_revision", revision));
                    let response = ui.interact(bounds.intersect(viewport), node_id, Sense::click());
                    response.widget_info(|| {
                        WidgetInfo::selected(
                            WidgetType::SelectableLabel,
                            true,
                            revision == self.selected,
                            name,
                        )
                    });
                    response.on_hover_cursor(CursorIcon::PointingHand)
                });
                let active = revision == edits.current();
                let selected = revision == self.selected;
                let emphasized = selected || response.as_ref().is_some_and(Response::hovered);
                paint_node(
                    &painter,
                    bounds,
                    name,
                    view.zoom,
                    palette,
                    NodeAppearance {
                        active,
                        selected,
                        emphasized,
                    },
                );
                if let Some(response) = response {
                    let response = response.on_hover_ui(|ui| {
                        ui.strong(name);
                        if name != action {
                            ui.label(action);
                        }
                        if let Some(canvas) = canvas {
                            ui.label(canvas);
                        }
                    });
                    if response.clicked() {
                        self.selected = revision;
                    }
                    if response.double_clicked() && !active {
                        restored = Some(revision);
                    }
                }
            }
        }
        background.on_hover_text("Glissez le fond pour vous déplacer · Molette pour zoomer");
        restored
    }
}

struct TreeLayout {
    centers: Vec<Pos2>,
    parents: Vec<Option<RevisionId>>,
    levels: Vec<Vec<RevisionId>>,
    active_path: Vec<bool>,
    bounds: Rect,
}

impl TreeLayout {
    fn new(edits: &EditHistory) -> Self {
        let count = edits.revision_count();
        let mut centers = vec![Pos2::ZERO; count];
        let mut parents = vec![None; count];
        let mut levels = Vec::<Vec<RevisionId>>::new();
        let mut pending = vec![(INITIAL_REVISION, 0)];
        let mut leaves = 0;
        // Assign columns to the leaves in display order. Each subtree owns a
        // contiguous interval, so branches at the same depth cannot overlap.
        while let Some((revision, depth)) = pending.pop() {
            if depth == levels.len() {
                levels.push(Vec::new());
            }
            levels[depth].push(revision);
            centers[revision].y = depth as f32 * LEVEL_STEP;
            let children = edits.children_of(revision);
            if children.is_empty() {
                centers[revision].x = leaves as f32 * LEAF_STEP;
                leaves += 1;
            } else {
                pending.extend(children.iter().rev().map(|&child| {
                    parents[child] = Some(revision);
                    (child, depth + 1)
                }));
            }
        }
        // Parents always precede their children in the revision arena.
        for revision in (0..count).rev() {
            if let [first, .., last] = edits.children_of(revision) {
                centers[revision].x = (centers[*first].x + centers[*last].x) * 0.5;
            } else if let [only] = edits.children_of(revision) {
                centers[revision].x = centers[*only].x;
            }
        }
        let bounds = Rect::from_min_max(
            Pos2::ZERO - CARD * 0.5,
            pos2(
                (leaves - 1) as f32 * LEAF_STEP,
                (levels.len() - 1) as f32 * LEVEL_STEP,
            ) + CARD * 0.5,
        );
        let mut active_path = vec![false; count];
        let mut cursor = Some(edits.current());
        while let Some(revision) = cursor {
            active_path[revision] = true;
            cursor = parents[revision];
        }
        Self {
            centers,
            parents,
            levels,
            active_path,
            bounds,
        }
    }

    fn visible_levels(&self, view: View, viewport: Rect) -> [usize; 2] {
        let top = view.world(viewport.min, viewport).y;
        let bottom = view.world(viewport.max, viewport).y;
        let len = self.levels.len();
        [
            ((top - CARD.y * 0.5) / LEVEL_STEP).floor() as usize,
            ((bottom + CARD.y * 0.5) / LEVEL_STEP).ceil() as usize + 1,
        ]
        .map(|index| index.min(len))
    }
}

#[derive(Clone, Copy)]
struct View {
    center: Pos2,
    zoom: f32,
}

impl View {
    fn fit(bounds: Rect, viewport: Rect) -> Self {
        let available = (viewport.size() - Vec2::splat(PADDING * 2.0)).max(Vec2::splat(1.0));
        Self {
            center: bounds.center(),
            zoom: (available / bounds.size()).min_elem().min(1.0),
        }
    }

    fn screen(self, world: Pos2, viewport: Rect) -> Pos2 {
        viewport.center() + (world - self.center) * self.zoom
    }

    fn world(self, screen: Pos2, viewport: Rect) -> Pos2 {
        self.center + (screen - viewport.center()) / self.zoom
    }

    fn zoom_at(&mut self, factor: f32, anchor: Pos2, viewport: Rect, minimum: f32) {
        let world = self.world(anchor, viewport);
        self.zoom = (self.zoom * factor).clamp(minimum, 3.0);
        self.center = world - (anchor - viewport.center()) / self.zoom;
    }
}

fn paint_edge(painter: &Painter, start: Pos2, stop: Pos2, color: Color32, zoom: f32) {
    let stroke = Stroke::new((1.7 * zoom).clamp(0.7, 2.5), color);
    if zoom < 0.2 || start.x == stop.x {
        painter.line_segment([start, stop], stroke);
    } else {
        let middle = (start.y + stop.y) * 0.5;
        painter.add(Shape::CubicBezier(CubicBezierShape::from_points_stroke(
            [start, pos2(start.x, middle), pos2(stop.x, middle), stop],
            false,
            Color32::TRANSPARENT,
            stroke,
        )));
    }
}

struct NodeAppearance {
    active: bool,
    selected: bool,
    emphasized: bool,
}

fn paint_node(
    painter: &Painter,
    bounds: Rect,
    name: &str,
    zoom: f32,
    palette: Palette,
    appearance: NodeAppearance,
) {
    let NodeAppearance {
        active,
        selected,
        emphasized,
    } = appearance;
    let border = if selected {
        palette.ink
    } else if active {
        ACCENT
    } else {
        palette.border
    };
    if bounds.height() < 7.0 {
        if selected {
            painter.circle_stroke(bounds.center(), 4.0, Stroke::new(1.0_f32, border));
        }
        let color = if active { ACCENT } else { border };
        painter.circle_filled(bounds.center(), if active { 3.0 } else { 1.4 }, color);
        return;
    }
    let fill = if emphasized {
        palette.border
    } else {
        palette.chrome
    };
    let radius = (6.0 * zoom).clamp(2.0, 10.0);
    painter.rect_filled(bounds, radius, fill);
    painter.rect_stroke(
        bounds,
        radius,
        Stroke::new(if active || selected { 2.0_f32 } else { 1.0 }, border),
        StrokeKind::Inside,
    );
    if active && bounds.height() >= 15.0 {
        painter.circle_filled(
            pos2(bounds.left() + 10.0 * zoom, bounds.center().y),
            (3.0 * zoom).max(1.5),
            ACCENT,
        );
    }
    if bounds.height() >= 15.0 {
        let size = (14.0 * zoom).max(10.0);
        let mut job = LayoutJob::simple(
            name.to_owned(),
            FontId::proportional(size),
            palette.ink,
            bounds.width() - 28.0 * zoom,
        );
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let text = painter.layout_job(job);
        let rect = Align2::CENTER_CENTER.anchor_size(bounds.center(), text.size());
        painter.galley(rect.min + vec2(3.0 * zoom, 0.0), text, palette.ink);
    }
}

impl NotesGraph {
    pub(super) fn show_history_graph(&mut self, ctx: &Context, palette: Palette) {
        let Some(graph) = &mut self.history_graph else {
            return;
        };
        match graph.show(ctx, &mut self.edits, palette) {
            Action::Browse => {}
            Action::Renamed => self.storage.changed(),
            Action::Void(choice) => {
                match choice {
                    VoidHistory::All => self.edits.void_history(self.document.active_id()),
                    VoidHistory::ParallelBranches => self.edits.void_parallel_branches(),
                }
                self.history_panel.reset();
                self.history_graph = Some(HistoryGraph::new(&self.edits));
                self.storage.changed();
                self.storage.expedite_save();
                ctx.request_repaint();
            }
            Action::Close => self.history_graph = None,
            Action::Restore(revision) => {
                self.history_graph = None;
                let previous_canvas = self.document.active_id();
                if self.edits.checkout(&mut self.document, revision) {
                    self.after_history_change(ctx, previous_canvas);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, FullOutput, PointerButton, RawInput};

    use crate::{
        board::{
            coordinates::WorldPoint,
            items::{Item, NoteKind, TextNote},
        },
        document::{Document, storage::Storage},
    };

    use super::*;

    fn note(text: &str, kind: NoteKind) -> Item {
        Item::Note(TextNote::new(WorldPoint::ZERO, text.into(), kind))
    }

    #[test]
    fn layout_centers_a_fork_with_unequal_branch_lengths() {
        let mut document = Document::default();
        let mut edits = EditHistory::default();
        edits.put_item(&mut document, None, note("Longue branche", NoteKind::Text));
        let long = edits.current();
        edits.put_item(&mut document, None, note("Suite", NoteKind::Text));
        let last = edits.current();
        assert!(edits.checkout(&mut document, INITIAL_REVISION));
        edits.put_item(&mut document, None, note("Branche courte", NoteKind::Text));
        let short = edits.current();

        let tree = TreeLayout::new(&edits);
        assert_eq!(tree.parents[last], Some(long));
        assert_eq!(tree.parents[short], Some(INITIAL_REVISION));
        assert_eq!(tree.centers[long].y, tree.centers[short].y);
        assert!(tree.centers[short].x - tree.centers[long].x > CARD.x);
        assert_eq!(tree.centers[long].x, tree.centers[last].x);
        assert_eq!(
            tree.centers[INITIAL_REVISION].x,
            (tree.centers[long].x + tree.centers[short].x) * 0.5
        );
        assert!(tree.active_path[short] && !tree.active_path[long]);

        let viewport = Rect::from_min_size(Pos2::ZERO, vec2(280.0, 320.0));
        let fit = View::fit(tree.bounds, viewport);
        assert!(viewport.contains(fit.screen(tree.bounds.min, viewport)));
        assert!(viewport.contains(fit.screen(tree.bounds.max, viewport)));
    }

    #[test]
    fn hovering_the_graph_background_shows_its_tooltip_alongside_the_root() {
        let ctx = Context::default();
        let mut edits = EditHistory::default();
        let mut graph = HistoryGraph::new(&edits);
        let mut frame = |time, events| {
            ctx.run(
                RawInput {
                    time: Some(time),
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(850.0, 630.0))),
                    events,
                    ..RawInput::default()
                },
                |ctx| {
                    graph.show(ctx, &mut edits, Palette::new(true));
                },
            )
        };

        frame(0.0, Vec::new());
        let shown = frame(0.1, Vec::new());
        let root = shown
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                Shape::Text(text) if text.galley.text() == "État de départ" => {
                    Some(text.visual_bounding_rect().center())
                }
                _ => None,
            })
            .expect("nœud de la racine");
        frame(0.2, vec![Event::PointerMoved(root + vec2(CARD.x, 0.0))]);
        frame(1.0, Vec::new());
        let hovered = frame(1.1, Vec::new());
        assert!(hovered.shapes.iter().any(|clipped| {
            matches!(&clipped.shape, Shape::Text(text) if text.galley.text().starts_with("Glissez le fond"))
        }));
    }

    #[test]
    fn the_graph_can_rename_restore_and_void_revisions() {
        let ctx = Context::default();
        let folder = tempfile::tempdir().unwrap();
        let document = Document::default();
        let storage =
            Storage::save_as(folder.path().join("Arbre.notesgraph"), &document, false).unwrap();
        let mut app = NotesGraph::new(&ctx, storage, document);
        app.edits
            .put_item(&mut app.document, None, note("Esquisse", NoteKind::Text));
        let first = app.edits.current();
        assert!(app.edits.undo(&mut app.document));
        app.edits
            .put_item(&mut app.document, None, note("1+2", NoteKind::Latex));
        let second = app.edits.current();
        app.history_graph = Some(HistoryGraph::new(&app.edits));

        let frame = |app: &mut NotesGraph, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(850.0, 630.0))),
                    events,
                    ..RawInput::default()
                },
                |ctx| app.show_history_graph(ctx, Palette::new(true)),
            )
        };
        let click = |app: &mut NotesGraph, output: &FullOutput, label| {
            let position = output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    Shape::Text(text) if text.galley.text() == label => {
                        Some(text.visual_bounding_rect().center())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("commande introuvable {label}"));
            let button = |pressed| Event::PointerButton {
                pos: position,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            frame(app, vec![Event::PointerMoved(position), button(true)]);
            frame(app, vec![button(false)])
        };

        frame(&mut app, Vec::new());
        let shown = frame(&mut app, Vec::new());
        assert_eq!(
            shown
                .shapes
                .iter()
                .filter(|shape| matches!(shape.shape, Shape::CubicBezier(_)))
                .count(),
            2
        );
        let shown = click(&mut app, &shown, "Ajout d’une note");
        assert_eq!(app.history_graph.as_ref().unwrap().selected, first);
        assert_eq!(app.edits.current(), second);
        click(&mut app, &shown, "Renommer…");
        frame(&mut app, Vec::new());
        let shown = frame(&mut app, vec![Event::Text("Version bleue".into())]);
        click(&mut app, &shown, "Enregistrer le nom");
        assert_eq!(app.edits.custom_name(first), Some("Version bleue"));
        assert_eq!(app.edits.current(), second);

        let shown = frame(&mut app, Vec::new());
        click(&mut app, &shown, "Revenir à cette révision");
        assert!(app.history_graph.is_none());
        assert_eq!(app.edits.current(), first);
        assert!(
            matches!(app.document.active().items(), [Item::Note(note)] if note.source == "Esquisse")
        );
        assert_eq!(app.edits.custom_name(first), Some("Version bleue"));
        app.edits.rename(first, " ");
        assert_eq!(app.edits.custom_name(first), None);
        assert_eq!(app.edits.describe(first).0, "Ajout d’une note");

        app.history_graph = Some(HistoryGraph::new(&app.edits));
        frame(&mut app, Vec::new());
        let shown = frame(&mut app, Vec::new());
        click(&mut app, &shown, "void parallel branches");
        frame(&mut app, Vec::new());
        let confirm = frame(&mut app, Vec::new());
        assert_eq!(app.edits.revision_count(), 3);
        click(&mut app, &confirm, "Annuler");
        frame(&mut app, Vec::new());
        let shown = frame(&mut app, Vec::new());
        click(&mut app, &shown, "void parallel branches");
        frame(&mut app, Vec::new());
        let confirm = frame(&mut app, Vec::new());
        click(&mut app, &confirm, "Supprimer");
        assert_eq!(app.edits.revision_count(), 2);

        frame(&mut app, Vec::new());
        let shown = frame(&mut app, Vec::new());
        click(&mut app, &shown, "void history");
        frame(&mut app, Vec::new());
        let confirm = frame(&mut app, Vec::new());
        click(&mut app, &confirm, "Supprimer");
        assert_eq!(app.edits.revision_count(), 1);
        assert!(
            matches!(app.document.active().items(), [Item::Note(note)] if note.source == "Esquisse")
        );
    }
}
