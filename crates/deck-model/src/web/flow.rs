//! Boxes in rows, columns and grids, laid out: every box with its place, and every line of words.
//!
//! Rows, columns, grids and blocks are worked out by Taffy. Words and tables are leaves to it, measured
//! here; a cell and a box inside a line are small layouts of their own.

use std::cell::{Cell as Num, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use taffy::prelude::*;
use taffy::style::Position;
use taffy::style::{ExpandedLengthPercentage, ExpandedLengthPercentageAuto};
use taffy::tree::{LayoutInput, LayoutOutput};
use taffy::{Baselines, compute_leaf_layout};

use crate::web::css::{Css, Edge, Kind, Seen, Sheet, VAlign};
use crate::web::html::{El, Node};
use crate::web::table::Table;
use crate::web::text::{BOX, Inset, Line, Para, Run};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Box2 {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// A line of a table, from corner to corner.
#[derive(Clone, Debug)]
pub struct Rule {
    pub from: (f32, f32),
    pub to: (f32, f32),
    pub edge: Edge,
}

/// One element where it stands on the slide.
#[derive(Debug)]
pub struct Placed {
    /// Its number, counted through the slide with the texts; `None` for words with no tag of their own.
    pub el: Option<usize>,
    /// The element that words with no tag of their own are in.
    pub within: usize,
    pub at: Box2,
    pub css: Css,
    pub words: Option<Words>,
    pub rules: Vec<Rule>,
    /// It stands in a line of words.
    pub inline: bool,
}

#[derive(Debug)]
pub struct Words {
    pub para: Rc<Para>,
    /// From the corner of the element, padding counted in.
    pub lines: Vec<Line>,
    pub left: f32,
    pub top: f32,
    /// The room the words had.
    pub room: Box2,
    /// How far they are turned, in degrees. Their lines then run along the height of the room.
    pub turn: u16,
}

pub enum Content {
    Words {
        para: Rc<Para>,
        boxes: Vec<Inline>,
        turn: u16,
    },
    Table(Box<Table>),
    /// Something drawn elsewhere, such as a chart or a picture, with the size it has by itself.
    Leaf {
        w: f32,
        h: f32,
    },
}

/// The attribute of an element that is a leaf here: its own width and height, in pixels.
pub const LEAF: &str = "data-leaf";
/// The attribute of an element a person dragged away: where to, and `closed` when the others have
/// filled its place.
pub const MOVED: &str = "data-moved";

/// A box inside a line, laid out by itself.
pub struct Inline {
    flow: Flow,
    margin: (f32, f32),
}

pub struct Flow {
    tree: TaffyTree<Content>,
    root: NodeId,
    of: Of,
}

/// What a box of the layout stands for: its element, the one it is in, and its styles.
struct Stands {
    el: Option<usize>,
    within: usize,
    css: Css,
    /// It only keeps the room of an element that was dragged away.
    ghost: bool,
}

type Of = HashMap<NodeId, Stands>;

/// An element that was dragged away, laid out by itself.
struct Loose {
    flow: Flow,
    x: f32,
    y: f32,
}

/// An element or a text with what is above it and its styles.
type Kid<'n, 's> = (&'n Node, Option<(Vec<Seen<'s>>, Css)>);

type Numbers = HashMap<*const Node, usize>;

/// Everything there is to know while a slide is taken apart.
pub struct Reader<'a> {
    pub sheet: &'a Sheet,
    pub numbers: Numbers,
    count: Num<usize>,
    loose: RefCell<Vec<Loose>>,
    /// The room of an element that was dragged away is laid out, so what was dragged off it is not
    /// placed a second time.
    ghost: Num<bool>,
}

/// Every element and text of a slide in order, the slide first.
pub fn number(slide: &El) -> Numbers {
    fn walk(el: &El, out: &mut Numbers) {
        for k in &el.kids {
            out.insert(std::ptr::from_ref(k), out.len() + 1);
            if let Node::El(e) = k {
                walk(e, out);
            }
        }
    }
    let mut out = HashMap::new();
    walk(slide, &mut out);
    out
}

/// The elements among the kids, each with its place, the way a style rule counts them.
pub fn seen(el: &El) -> Vec<Option<Seen<'_>>> {
    let of = el.els().count();
    let mut at = 0;
    let mut out = Vec::with_capacity(el.kids.len());
    for k in &el.kids {
        out.push(match k {
            Node::El(el) => {
                at += 1;
                Some(Seen { el, at: at - 1, of })
            }
            Node::Text(_) => None,
        });
    }
    out
}

fn blank(text: &str) -> bool {
    !text.is_empty() && text.trim_matches(' ').is_empty()
}

#[derive(Default)]
struct Gathered {
    text: String,
    runs: Vec<Run>,
    insets: Vec<Inset>,
    boxes: Vec<Inline>,
}

impl<'a> Reader<'a> {
    pub fn new(slide: &El, sheet: &'a Sheet) -> Self {
        Self {
            sheet,
            numbers: number(slide),
            count: Num::new(0),
            loose: RefCell::default(),
            ghost: Num::new(false),
        }
    }

    fn more(&self) -> Result<(), String> {
        self.count.set(self.count.get() + 1);
        match self.count.get() > 20_000 {
            true => Err("the slide has too many parts".into()),
            false => Ok(()),
        }
    }

    /// An element with all it holds, as a layout of its own.
    pub fn flow(&self, path: &[Seen], css: Css, me: usize) -> Result<Flow, String> {
        let mut tree = TaffyTree::new();
        tree.disable_rounding();
        let mut of = HashMap::new();
        let root = self.block(&mut tree, &mut of, path, css, me)?;
        Ok(Flow { tree, root, of })
    }

    fn block(
        &self,
        tree: &mut TaffyTree<Content>,
        of: &mut Of,
        path: &[Seen],
        css: Css,
        me: usize,
    ) -> Result<NodeId, String> {
        self.more()?;
        let el = path.last().expect("an element").el;
        let fail = |e: taffy::TaffyError| e.to_string();
        if css.place.item_is_table && css.place.display != Display::None {
            let table = Table::new(self, path, &css)?;
            let place = Style { border: Rect::zero(), padding: Rect::zero(), ..css.place.clone() };
            let node =
                tree.new_leaf_with_context(place, Content::Table(Box::new(table))).map_err(fail)?;
            of.insert(node, Stands { el: Some(me), within: me, css, ghost: false });
            return Ok(node);
        }
        if let Some(size) = el.attr(LEAF) {
            let mut size = size.split(' ').map(|n| n.parse().unwrap_or(0.0));
            let (w, h) = (size.next().unwrap_or(0.0), size.next().unwrap_or(0.0));
            let node = tree
                .new_leaf_with_context(css.place.clone(), Content::Leaf { w, h })
                .map_err(fail)?;
            of.insert(node, Stands { el: Some(me), within: me, css, ghost: false });
            return Ok(node);
        }
        let rows = matches!(css.place.display, Display::Flex | Display::Grid);
        let mut kids: Vec<Kid> = Vec::new();
        for (k, s) in el.kids.iter().zip(seen(el)) {
            let styled = match s {
                None => None,
                Some(s) => {
                    let own: Vec<Seen> = path.iter().copied().chain([s]).collect();
                    let mut css = self.sheet.css(&own, &css);
                    if css.place.display == Display::None {
                        continue;
                    }
                    if rows || s.el.attr(MOVED).is_some() {
                        css.kind = Kind::Block;
                    }
                    Some((own, css))
                }
            };
            kids.push((k, styled));
        }
        let inline = |k: &Kid| k.1.as_ref().is_none_or(|(_, c)| c.kind != Kind::Block);
        if !rows && !kids.is_empty() && kids.iter().all(inline) {
            let content = self.words(&kids, &css)?;
            let node = tree.new_leaf_with_context(css.place.clone(), content).map_err(fail)?;
            of.insert(node, Stands { el: Some(me), within: me, css, ghost: false });
            return Ok(node);
        }
        let mut nodes = Vec::new();
        let mut at = 0;
        while at < kids.len() {
            if inline(&kids[at]) {
                let many = kids[at..].iter().take_while(|k| inline(k)).count();
                let some = &kids[at..at + many];
                at += many;
                if some.iter().all(|k| matches!(k.0, Node::Text(t) if blank(t))) {
                    continue;
                }
                let content = self.words(some, &css)?;
                let node = tree
                    .new_leaf_with_context(
                        Style { display: Display::Block, ..Style::default() },
                        content,
                    )
                    .map_err(fail)?;
                of.insert(node, Stands { el: None, within: me, css: css.inside(), ghost: false });
                nodes.push(node);
                continue;
            }
            let (k, styled) = &kids[at];
            let (own, css) = styled.clone().expect("a block is an element");
            let number = self.numbers[&std::ptr::from_ref(*k)];
            at += 1;
            if let Some(to) = own.last().and_then(|s| s.el.attr(MOVED)) {
                if !self.ghost.get() {
                    self.away(&own, &css, number, to)?;
                }
                if to.ends_with("closed") {
                    continue;
                }
                let within = self.ghost.replace(true);
                let node = self.block(tree, of, &own, css, number);
                self.ghost.set(within);
                let node = node?;
                if let Some(stands) = of.get_mut(&node) {
                    stands.ghost = true;
                }
                nodes.push(node);
                continue;
            }
            nodes.push(self.block(tree, of, &own, css, number)?);
        }
        let node = tree.new_with_children(css.place.clone(), &nodes).map_err(fail)?;
        of.insert(node, Stands { el: Some(me), within: me, css, ghost: false });
        Ok(node)
    }

    /// Lay out an element where a person put it, away from its row.
    fn away(&self, path: &[Seen], css: &Css, me: usize, to: &str) -> Result<(), String> {
        let n: Vec<f32> = to.split(' ').map_while(|n| n.parse().ok()).collect();
        let [x, y, w, h] = n[..] else { return Err(format!("“{to}” is not a place")) };
        let mut css = css.clone();
        let auto = LengthPercentageAuto::auto;
        css.place.position = Position::Relative;
        css.place.inset = Rect { top: auto(), right: auto(), bottom: auto(), left: auto() };
        css.place.margin = Rect::zero();
        css.place.size = Size { width: length(w), height: Dimension::auto() };
        css.place.min_size = Size { width: auto(), height: length(h) };
        css.place.max_size = Size { width: auto(), height: auto() };
        css.place.aspect_ratio = None;
        let flow = self.flow(path, css, me)?;
        self.loose.borrow_mut().push(Loose { flow, x, y });
        Ok(())
    }

    fn words(&self, kids: &[Kid], css: &Css) -> Result<Content, String> {
        let mut all = Gathered::default();
        for (k, styled) in kids {
            self.gather(k, styled.as_ref(), css, &mut all)?;
        }
        let para = Para::new(all.text, all.runs, all.insets, css.words.clone(), css.align);
        Ok(Content::Words { para: Rc::new(para), boxes: all.boxes, turn: css.turn })
    }

    fn gather(
        &self,
        k: &Node,
        styled: Option<&(Vec<Seen>, Css)>,
        css: &Css,
        all: &mut Gathered,
    ) -> Result<(), String> {
        self.more()?;
        let number = self.numbers[&std::ptr::from_ref(k)];
        let start = all.text.len();
        let el = match k {
            Node::Text(t) => {
                // A space after a space is not seen.
                let twice = all.text.ends_with([' ', '\n']) || all.text.is_empty();
                let t = if twice && blank(t) && !all.text.is_empty() { "" } else { t };
                all.text.push_str(t);
                all.runs.push(Run {
                    at: start..all.text.len(),
                    set: css.words.clone(),
                    nowrap: css.nowrap,
                    from: Some(number),
                });
                return Ok(());
            }
            Node::El(e) if e.tag == "br" => {
                all.text.push('\n');
                all.runs.push(Run {
                    at: start..all.text.len(),
                    set: css.words.clone(),
                    nowrap: false,
                    from: None,
                });
                return Ok(());
            }
            Node::El(e) => e,
        };
        let (path, own) = styled.expect("an element has its styles");
        let bare = own.fill.is_none()
            && own.edges.iter().all(|e| e.width == 0.0)
            && own.place.padding == Rect::zero()
            && own.place.margin == Rect::zero();
        if own.kind == Kind::InlineBlock || !bare {
            let px = |l: LengthPercentageAuto| match l.expand() {
                ExpandedLengthPercentageAuto::Length(px) => px,
                _ => 0.0,
            };
            let m = own.place.margin.map(px);
            let mut own = own.clone();
            if css.turn != 0 {
                own.turn = 0;
            }
            let mut flow = self.flow(path, own.clone(), number)?;
            let (size, base) = flow.size(Size::MAX_CONTENT);
            all.text.push(BOX);
            all.runs.push(Run {
                at: start..all.text.len(),
                set: css.words.clone(),
                nowrap: false,
                from: None,
            });
            all.insets.push(Inset {
                at: start,
                w: size.width + m.left + m.right,
                h: size.height + m.top + m.bottom,
                base: m.top + base.unwrap_or(size.height + m.bottom),
                valign: own.valign,
            });
            all.boxes.push(Inline { flow, margin: (m.left, m.top) });
            return Ok(());
        }
        for (k, s) in el.kids.iter().zip(seen(el)) {
            let styled = match s {
                None => None,
                Some(s) => {
                    let inner: Vec<Seen> = path.iter().copied().chain([s]).collect();
                    let mut css = self.sheet.css(&inner, own);
                    if css.kind == Kind::Block {
                        css.kind = Kind::InlineBlock;
                    }
                    Some((inner, css))
                }
            };
            self.gather(k, styled.as_ref(), own, all)?;
        }
        Ok(())
    }
}

fn leaf(inputs: LayoutInput, content: Option<&mut Content>, style: &Style) -> LayoutOutput {
    let Some(content) = content else {
        return compute_leaf_layout(inputs, style, |_, _| 0.0, |_, _| Size::ZERO);
    };
    let mut base = None;
    let set = inputs.known_dimensions.width.is_some() || !style.size.width.is_auto();
    // The space it gives has the padding taken off already; the known size has not.
    let mut out = compute_leaf_layout(
        inputs,
        style,
        |_, _| 0.0,
        |_, space| match content {
            Content::Words { para, turn, .. } if *turn != 0 => {
                let room = match space.height {
                    AvailableSpace::Definite(h) => h.min(para.reach().1),
                    AvailableSpace::MinContent | AvailableSpace::MaxContent => para.reach().1,
                };
                let lines = para.lines(room);
                let wide = lines.last().map_or(0.0, |l| l.top + l.height);
                Size { width: wide, height: room }
            }
            Content::Words { para, .. } => {
                let room = match space.width {
                    AvailableSpace::Definite(w) if set => w.min(para.reach().1),
                    // A box that finds its own width never breaks a word to fit.
                    AvailableSpace::Definite(w) => w.max(para.reach().0).min(para.reach().1),
                    AvailableSpace::MinContent => para.reach().0,
                    AvailableSpace::MaxContent => para.reach().1,
                };
                let lines = para.lines(room);
                base = lines.first().map(|l| l.base);
                let high = lines.last().map_or(0.0, |l| l.top + l.height);
                Size { width: room, height: high }
            }
            Content::Leaf { w, h } => {
                let width = match space.width {
                    AvailableSpace::Definite(room) if *h > 0.0 => w.min(room),
                    AvailableSpace::Definite(room) => room,
                    AvailableSpace::MinContent => 0.0,
                    AvailableSpace::MaxContent => *w,
                };
                // A picture keeps its shape; the others take the height that is common for them.
                let height = if *w > 0.0 && *h > 0.0 { width * *h / *w } else { 240.0 };
                Size { width, height }
            }
            Content::Table(table) => {
                let known = space.width.into_option().filter(|_| set);
                let (width, height) = table.size(known, space.width);
                Size { width, height }
            }
        },
    );
    if let Some(base) = base {
        let top = |l: LengthPercentage| match l.expand() {
            ExpandedLengthPercentage::Length(px) => px,
            ExpandedLengthPercentage::Percent(_) => 0.0,
        };
        let first = Some(base + top(style.padding.top) + top(style.border.top));
        out.baselines = Baselines { first, last: first };
    }
    out
}

impl Flow {
    /// Lay it out in the space there is, and give its size and the baseline of its first line.
    pub fn size(&mut self, space: Size<AvailableSpace>) -> (Size<f32>, Option<f32>) {
        let done =
            self.tree.compute_layout_with_measure(self.root, space, |i, _, c, s| leaf(i, c, s));
        debug_assert!(done.is_ok());
        let size = self.tree.layout(self.root).map_or(Size::ZERO, |l| l.size);
        (size, self.first_base(self.root))
    }

    fn first_base(&self, node: NodeId) -> Option<f32> {
        if let Some(Content::Words { para, .. }) = self.tree.get_node_context(node) {
            let l = self.tree.layout(node).ok()?;
            let line = para.lines(l.content_box_width()).into_iter().next()?;
            return Some(line.base + l.padding.top + l.border.top);
        }
        let kids = self.tree.children(node).ok()?;
        kids.into_iter()
            .find_map(|k| Some(self.first_base(k)? + self.tree.layout(k).ok()?.location.y))
    }

    /// Give it a width, for a cell of a table.
    pub fn widen(&mut self, width: Dimension) {
        let mut style = self.tree.style(self.root).expect("the root").clone();
        style.size.width = width;
        style.size.height = Dimension::auto();
        style.min_size =
            Size { width: LengthPercentageAuto::auto(), height: LengthPercentageAuto::auto() };
        let _ = self.tree.set_style(self.root, style);
    }

    /// Everything in it where it stands, `x` and `y` being its corner.
    pub fn place(&mut self, x: f32, y: f32, skip: bool, out: &mut Vec<Placed>) {
        self.put(self.root, x, y, skip, out);
    }

    fn put(&mut self, node: NodeId, x: f32, y: f32, skip: bool, out: &mut Vec<Placed>) {
        let Ok(l) = self.tree.layout(node).copied() else { return };
        let Stands { el, within, css, ghost } = &self.of[&node];
        if *ghost {
            return;
        }
        let (el, within, css) = (*el, *within, css.clone());
        let at = Box2 { x, y, w: l.size.width, h: l.size.height };
        let (left, top) = (l.border.left + l.padding.left, l.border.top + l.padding.top);
        let room =
            Box2 { x: x + left, y: y + top, w: l.content_box_width(), h: l.content_box_height() };
        let mut me = Placed { el, within, at, css, words: None, rules: Vec::new(), inline: false };
        match self.tree.get_node_context_mut(node) {
            Some(Content::Words { para, boxes, turn }) => {
                let turn = *turn;
                let lines = para.lines(if turn == 0 { room.w } else { room.h });
                // The lines of turned words are those of a box around the same middle whose sides
                // changed places, and what stands among them is turned with them.
                let (x, y) = match turn {
                    0 => (room.x, room.y),
                    _ => (room.x + (room.w - room.h) / 2.0, room.y + (room.h - room.w) / 2.0),
                };
                let mut inner = Vec::new();
                for (n, bx, by) in lines.iter().flat_map(|l| &l.boxes) {
                    let b = &mut boxes[*n];
                    b.flow.place(x + bx + b.margin.0, y + by + b.margin.1, false, &mut inner);
                }
                inner.iter_mut().for_each(|p| p.inline = true);
                me.words = Some(Words { para: para.clone(), lines, left, top, room, turn });
                out.push(me);
                out.extend(inner);
                return;
            }
            Some(Content::Table(table)) => {
                table.arrange(at.w, Some(at.h));
                // Its lines are drawn over its cells, and under what comes after it.
                let css = me.css.inside();
                let rules = table.rules(x, y);
                out.push(me);
                table.place(x, y, out);
                out.push(Placed { el: None, within, at, css, words: None, rules, inline: false });
                return;
            }
            Some(Content::Leaf { .. }) | None => {}
        }
        if !skip {
            out.push(me);
        }
        for kid in self.tree.children(node).unwrap_or_default() {
            let to = self.tree.layout(kid).map(|l| l.location).unwrap_or_default();
            self.put(kid, x + to.x, y + to.y, false, out);
        }
    }
}

/// A place for everything on a slide of this width and height, in pixels. What was dragged away comes
/// last, each part with the corner of its own.
pub fn lay_out(slide: &El, sheet: &Sheet, (w, h): (f32, f32)) -> Result<Vec<Placed>, String> {
    let reader = Reader::new(slide, sheet);
    let path = [Seen { el: slide, at: 0, of: 1 }];
    let mut css = sheet.css(&path, &Css::page());
    css.place.position = Position::Relative;
    css.place.size = Size { width: length(w), height: length(h) };
    let mut flow = reader.flow(&path, css, 0)?;
    flow.size(Size { width: length(w), height: length(h) });
    let mut placed = Vec::new();
    flow.place(0.0, 0.0, false, &mut placed);
    let mut loose = reader.loose.into_inner();
    for l in &mut loose {
        l.flow.size(Size { width: AvailableSpace::MaxContent, height: AvailableSpace::MaxContent });
        l.flow.place(l.x, l.y, false, &mut placed);
    }
    Ok(placed)
}

/// How far a cell's words go down in a cell that is higher than they are.
pub fn drop(valign: VAlign, spare: f32) -> f32 {
    match valign {
        VAlign::Middle => spare / 2.0,
        VAlign::Bottom => spare,
        _ => 0.0,
    }
}
