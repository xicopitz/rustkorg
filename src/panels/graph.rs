//! Read-only routing view: programs on the left, the software sinks they play through in
//! the middle, and the hardware those sinks reach on the right. Dots travel along each
//! connection in the direction audio flows. Nodes can be dragged to untangle them.

use crate::app::AppState;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::*;
use gpui_kit::{
    canvas, div, fill, point, px, size, Bounds, Context, Entity, FontWeight, Hsla, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, PathBuilder, Pixels, Point, Render, Subscription,
    Window,
};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

const NODE_WIDTH: f32 = 210.0;
const NODE_HEIGHT: f32 = 36.0;
const ROW_GAP: f32 = 12.0;
const COLUMN_GAP: f32 = 90.0;

pub struct GraphView {
    state: Entity<AppState>,
    /// Where the user dragged nodes to, by node key.
    moved: HashMap<String, Point<Pixels>>,
    /// The node being dragged and where in it the pointer grabbed.
    dragging: Option<(String, Point<Pixels>)>,
    /// The drawing area as of the last frame.
    area: Rc<Cell<Bounds<Pixels>>>,
    started: Instant,
    _observe: Subscription,
}

struct Node {
    key: String,
    label: String,
    at: Point<Pixels>,
    accent: Hsla,
}

impl Node {
    fn left(&self) -> Point<Pixels> {
        self.at + point(px(0.), px(NODE_HEIGHT / 2.))
    }
    fn right(&self) -> Point<Pixels> {
        self.at + point(px(NODE_WIDTH), px(NODE_HEIGHT / 2.))
    }
}

impl GraphView {
    pub fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        Self {
            _observe: cx.observe(&state, |_, _, cx| cx.notify()),
            state,
            moved: HashMap::new(),
            dragging: None,
            area: Rc::new(Cell::new(Bounds::new(
                Point::default(),
                size(px(860.), px(500.)),
            ))),
            started: Instant::now(),
        }
    }

    fn node(&self, key: String, label: &str, x: f32, row: usize, accent: Hsla) -> Node {
        let default = point(px(x), px(row as f32 * (NODE_HEIGHT + ROW_GAP)));
        Node {
            at: self.moved.get(&key).copied().unwrap_or(default),
            key,
            label: label.to_string(),
            accent,
        }
    }

    fn drag(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some((key, grab)) = &self.dragging else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.dragging = None;
            return;
        }
        let area = self.area.get();
        let at = event.position - area.origin - *grab;
        let limit = |v: Pixels, space: Pixels, node: f32| v.min(space - px(node)).max(px(0.));
        let at = point(
            limit(at.x, area.size.width, NODE_WIDTH),
            limit(at.y, area.size.height, NODE_HEIGHT),
        );
        self.moved.insert(key.clone(), at);
        cx.notify();
    }
}

impl Render for GraphView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (app_color, sink_color, hardware_color, flow) =
            (theme.yellow, theme.blue, theme.magenta, theme.green);
        let graph = &self.state.read(cx).graph;

        let min_width = NODE_WIDTH * 3.0 + COLUMN_GAP * 2.0;
        let right = f32::from(self.area.get().size.width).max(min_width) - NODE_WIDTH;

        // A sink is hardware if some other sink loops back into it.
        let hardware: HashSet<&str> = graph.routes.iter().map(|(_, hw)| hw.as_str()).collect();
        let (hardware, software): (Vec<_>, Vec<_>) = graph
            .sinks
            .iter()
            .partition(|(_, name)| hardware.contains(name.as_str()));

        let streams: Vec<(Node, Option<u32>)> = graph
            .streams
            .iter()
            .enumerate()
            .map(|(row, (id, app, sink))| {
                let key = format!("stream:{id}");
                (self.node(key, app, 0.0, row, app_color), *sink)
            })
            .collect();
        let sink_nodes: Vec<(u32, &str, Node)> = [
            (&software, right / 2.0, sink_color),
            (&hardware, right, hardware_color),
        ]
        .into_iter()
        .flat_map(|(sinks, x, color)| {
            sinks
                .iter()
                .enumerate()
                .map(move |(row, (id, name))| (*id, name.as_str(), x, row, color))
        })
        .map(|(id, name, x, row, color)| {
            let node = self.node(format!("sink:{id}"), name, x, row, color);
            (id, name, node)
        })
        .collect();

        let mut lines = Vec::new();
        for (node, sink) in &streams {
            if let Some((_, _, to)) = sink_nodes.iter().find(|(id, _, _)| Some(*id) == *sink) {
                lines.push((node.right(), to.left(), flow));
            }
        }
        for (from, to) in &graph.routes {
            let find = |name: &str| sink_nodes.iter().find(|(_, n, _)| *n == name);
            if let (Some((_, _, from)), Some((_, _, to))) = (find(from), find(to)) {
                lines.push((from.right(), to.left(), hardware_color));
            }
        }

        let rows = streams.len().max(software.len()).max(hardware.len());
        let empty = rows == 0;
        let min_height = rows as f32 * (NODE_HEIGHT + ROW_GAP);
        let nodes: Vec<Node> = streams
            .into_iter()
            .map(|(node, _)| node)
            .chain(sink_nodes.into_iter().map(|(_, _, node)| node))
            .collect();
        let time = self.started.elapsed().as_secs_f32();
        let area = self.area.clone();

        div()
            .size_full()
            .p_4()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Routing"),
                    )
                    .child(div().text_color(theme.muted_foreground).child(if empty {
                        "No audio streams or sinks detected."
                    } else {
                        "Apps → sinks → hardware. Drag boxes to rearrange."
                    })),
            )
            .child(
                div()
                    .id("graph")
                    .flex_1()
                    .min_h_0()
                    .overflow_scroll()
                    .child(
                        div()
                            .relative()
                            .size_full()
                            .min_w(px(min_width))
                            .min_h(px(min_height))
                            .on_mouse_move(cx.listener(Self::drag))
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|this, _, _, _| this.dragging = None),
                            )
                            .child(
                                canvas(
                                    move |bounds, _, _| area.set(bounds),
                                    move |bounds, _, window, _| {
                                        for (from, to, color) in lines {
                                            let origin = bounds.origin;
                                            paint_flow(
                                                origin + from,
                                                origin + to,
                                                color,
                                                time,
                                                window,
                                            );
                                        }
                                    },
                                )
                                .absolute()
                                .size_full(),
                            )
                            .children(nodes.into_iter().map(|node| {
                                let key = node.key.clone();
                                let at = node.at;
                                div()
                                    .absolute()
                                    .left(at.x)
                                    .top(at.y)
                                    .w(px(NODE_WIDTH))
                                    .h(px(NODE_HEIGHT))
                                    .px_3()
                                    .flex()
                                    .items_center()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(node.accent)
                                    .bg(theme.group_box)
                                    .cursor_grab()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, event: &MouseDownEvent, _, _| {
                                            let grab = event.position - this.area.get().origin - at;
                                            this.dragging = Some((key.clone(), grab));
                                        }),
                                    )
                                    .child(div().w_full().truncate().child(node.label))
                            })),
                    ),
            )
    }
}

/// Draws a curve from `from` to `to` with dots moving along it.
fn paint_flow(from: Point<Pixels>, to: Point<Pixels>, color: Hsla, time: f32, window: &mut Window) {
    const DOT_SPACING: f32 = 24.0;
    const SPEED: f32 = 50.0; // pixels per second
    let reach = ((to.x - from.x) / 2.).max(px(40.));
    let (a, b) = (from + point(reach, px(0.)), to - point(reach, px(0.)));

    let mut path = PathBuilder::stroke(px(1.5));
    path.move_to(from);
    path.cubic_bezier_to(to, a, b);
    if let Ok(path) = path.build() {
        window.paint_path(path, color.opacity(0.35));
    }

    let delta = to - from;
    let length = f32::from(delta.x).hypot(f32::from(delta.y)).max(1.0);
    let mut distance = (time * SPEED) % DOT_SPACING;
    while distance < length {
        let (t, u) = (distance / length, 1.0 - distance / length);
        let at = |p: fn(&Point<Pixels>) -> Pixels| {
            p(&from) * (u * u * u)
                + p(&a) * (3.0 * u * u * t)
                + p(&b) * (3.0 * u * t * t)
                + p(&to) * (t * t * t)
        };
        let dot = Bounds::new(
            point(at(|p| p.x) - px(2.), at(|p| p.y) - px(2.)),
            size(px(4.), px(4.)),
        );
        window.paint_quad(fill(dot, color).corner_radii(px(2.)));
        distance += DOT_SPACING;
    }
}
