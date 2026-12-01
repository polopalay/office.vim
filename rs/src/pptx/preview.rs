//! `office pptx render <file> <cols>`: draw every slide as a character grid with
//! text blocks, tables, fills, colors, bold/italic/underline at their positions.
//! Output: the lines, `@@STYLE@@`, then `line byte_start byte_len b i u fg bg`
//! (a color is `-` where the editor's own applies).
//! ponytail: no images, charts, SmartArt, rotation or font sizes; table styles
//! are ignored; color transforms are RGB approximations.

use super::{read_part, resolve, Line, Res, Zip, BREAK};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use unicode_width::UnicodeWidthChar;

// ---- a minimal DOM ----

#[derive(Default)]
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    kids: Vec<Node>,
    text: String,
    /// Number of an `a:p` within its part, matching `super::paragraphs`.
    ord: usize,
}

impl Node {
    fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.0 == k).map(|a| a.1.as_str())
    }
    fn num(&self, k: &str) -> Option<f64> {
        self.attr(k)?.parse().ok()
    }
    fn child(&self, name: &str) -> Option<&Node> {
        self.kids.iter().find(|k| k.name == name)
    }
    fn path(&self, path: &str) -> Option<&Node> {
        path.split('/').try_fold(self, |n, p| n.child(p))
    }
    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.kids.iter().filter(move |k| k.name == name)
    }
}

fn node(e: &BytesStart) -> Res<Node> {
    let mut n = Node { name: String::from_utf8_lossy(e.name().as_ref()).into_owned(), ..Node::default() };
    for a in e.attributes() {
        let a = a?;
        n.attrs.push((String::from_utf8_lossy(a.key.as_ref()).into_owned(), a.unescape_value()?.into_owned()));
    }
    Ok(n)
}

fn parse(xml: &str) -> Res<Node> {
    let mut reader = Reader::from_str(xml.trim_start_matches('\u{feff}'));
    let mut stack = vec![Node::default()];
    let (mut count, mut fallback) = (0, 0usize);
    let mut number = |n: &mut Node, fallback: usize| {
        if n.name == "a:p" && fallback == 0 {
            n.ord = count;
            count += 1;
        }
    };
    loop {
        match reader.read_event()? {
            Event::Start(e) => {
                let mut n = node(&e)?;
                number(&mut n, fallback);
                fallback += usize::from(n.name == "mc:Fallback");
                stack.push(n);
            }
            Event::Empty(e) => {
                let mut n = node(&e)?;
                number(&mut n, fallback);
                stack.last_mut().ok_or("bad xml")?.kids.push(n);
            }
            Event::End(_) => {
                let n = stack.pop().ok_or("bad xml")?;
                let parent = stack.last_mut().ok_or("bad xml")?;
                // keep only the preferred branch of mc:AlternateContent
                match n.name.as_str() {
                    "mc:Fallback" => fallback -= 1,
                    "mc:AlternateContent" | "mc:Choice" => parent.kids.extend(n.kids),
                    _ => parent.kids.push(n),
                }
            }
            Event::Text(t) => stack.last_mut().ok_or("bad xml")?.text.push_str(&t.unescape()?),
            Event::Eof => break,
            _ => {}
        }
    }
    stack.pop().and_then(|mut root| root.kids.pop()).ok_or_else(|| "empty xml".into())
}

fn load(zip: &mut Zip, part: &str) -> Res<Node> {
    parse(&read_part(zip, part)?)
}

/// Target of the first relationship of `part` whose type ends with `kind`.
fn related(zip: &mut Zip, part: &str, kind: &str) -> Option<String> {
    let (dir, file) = part.rsplit_once('/')?;
    let rels = load(zip, &format!("{dir}/_rels/{file}.rels")).ok()?;
    let rel = rels.kids.iter().find(|r| r.attr("Type").is_some_and(|t| t.ends_with(kind)))?;
    Some(resolve(dir, rel.attr("Target")?))
}

// ---- colors ----

type Rgb = [u8; 3];

struct Colors {
    scheme: Node,
    map: Node,
}

impl Colors {
    /// The color held by a `a:solidFill`-like element.
    fn of(&self, holder: &Node) -> Option<Rgb> {
        let c = holder.kids.iter().find(|k| k.name.ends_with("Clr"))?;
        let rgb = match c.name.as_str() {
            "a:srgbClr" => hex(c.attr("val")?)?,
            "a:sysClr" => hex(c.attr("lastClr")?)?,
            "a:prstClr" => match c.attr("val")? {
                "white" => [255; 3],
                "black" => [0; 3],
                _ => return None,
            },
            "a:schemeClr" => {
                let v = c.attr("val")?;
                let v = self.map.attr(v).unwrap_or(v);
                let entry = self.scheme.child(&format!("a:{v}"))?;
                entry.kids.first().and_then(|k| hex(k.attr(if k.name == "a:sysClr" { "lastClr" } else { "val" })?))?
            }
            _ => return None,
        };
        let pct = |name: &str| c.child(name).and_then(|n| n.num("val")).map(|v| v / 100_000.0);
        Some(rgb.map(|v| {
            let mut v = v as f64;
            if let Some(t) = pct("a:tint") {
                v = v * t + 255.0 * (1.0 - t);
            }
            v *= pct("a:shade").unwrap_or(1.0) * pct("a:lumMod").unwrap_or(1.0);
            v += 255.0 * pct("a:lumOff").unwrap_or(0.0);
            v.clamp(0.0, 255.0) as u8
        }))
    }

    /// None = no fill specified; Some(None) = explicitly transparent.
    fn fill(&self, props: &Node) -> Option<Option<Rgb>> {
        for k in &props.kids {
            match k.name.as_str() {
                "a:noFill" => return Some(None),
                "a:solidFill" => return Some(self.of(k)),
                "a:gradFill" => return Some(k.path("a:gsLst/a:gs").and_then(|g| self.of(g))),
                _ => {}
            }
        }
        None
    }
}

fn hex(s: &str) -> Option<Rgb> {
    let v = u32::from_str_radix(s, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

// ---- canvas ----

#[derive(Clone, Copy, PartialEq)]
struct Style {
    b: bool,
    i: bool,
    u: bool,
    fg: Rgb,
    /// None: the editor background.
    bg: Option<Rgb>,
}

/// (text-view line, character index in it) a drawn character comes from.
type Owner = Option<(usize, usize)>;
type Ch = (char, Style, Owner);

#[derive(Clone)]
struct Cell {
    /// Empty for the second half of a wide character.
    s: String,
    style: Style,
    used: bool,
    /// One entry per character of `s`.
    owners: Vec<Owner>,
}

struct Canvas {
    cols: usize,
    blank: Cell,
    rows: Vec<Vec<Cell>>,
}

impl Canvas {
    fn row(&mut self, y: usize) -> &mut Vec<Cell> {
        while self.rows.len() <= y {
            self.rows.push(vec![self.blank.clone(); self.cols]);
        }
        &mut self.rows[y]
    }

    /// Backgrounds never erase text.
    fn fill(&mut self, x: usize, y: usize, w: usize, h: usize, bg: Rgb) {
        let end = (x + w).min(self.cols);
        for r in y..y + h {
            for c in self.row(r).iter_mut().take(end).skip(x) {
                if !c.used {
                    c.style.bg = Some(bg);
                }
            }
        }
    }

    /// Draw a border character, never over text.
    fn line(&mut self, x: usize, y: usize, c: char) {
        let cell = &mut self.row(y)[x];
        if !cell.used {
            cell.s = c.to_string();
            cell.style.fg = [160; 3];
            cell.used = true;
            cell.owners = vec![None];
        }
    }

    /// A horizontal table border. `above` / `below`: the edges that have a
    /// vertical line on that side; `open`: columns without a line (merged).
    fn rule(&mut self, y: usize, edges: &[usize], above: &[bool], below: &[bool], open: &[bool]) {
        let drawn = |n: usize| open.get(n) == Some(&false);
        for (n, &edge) in edges.iter().enumerate() {
            let (left, right) = (n > 0 && drawn(n - 1), drawn(n));
            let mask = u8::from(above[n]) | u8::from(below[n]) << 1 | u8::from(left) << 2 | u8::from(right) << 3;
            // indexed by up, down, left, right
            let c = [' ', '│', '│', '│', '─', '┘', '┐', '┤', '─', '└', '┌', '├', '─', '┴', '┬', '┼'][mask as usize];
            if c != ' ' {
                self.line(edge, y, c);
            }
            if right {
                for x in edge + 1..edges[n + 1] {
                    self.line(x, y, '─');
                }
            }
        }
    }

    /// Write one line at row `y`, or at the first row below where it does not
    /// collide with other text. Returns the row used.
    fn text(&mut self, x: usize, mut y: usize, line: &[Ch]) -> usize {
        let width: usize = line.iter().map(|c| char_width(c.0)).sum();
        let x = x.min(self.cols.saturating_sub(width));
        let end = (x + width).min(self.cols);
        while self.row(y)[x..end].iter().any(|c| c.used) {
            y += 1;
        }
        let row = self.row(y);
        let mut at = x;
        for &(ch, mut style, owner) in line {
            let w = char_width(ch);
            if w == 0 {
                if at > x {
                    if let Some(prev) = row[..at].iter_mut().rev().find(|c| !c.s.is_empty()) {
                        prev.s.push(ch);
                        prev.owners.push(owner);
                    }
                }
                continue;
            }
            if at + w > row.len() {
                break;
            }
            // text without its own highlight sits on whatever is underneath
            for (k, c) in row[at..at + w].iter_mut().enumerate() {
                style.bg = c.style.bg;
                let first = k == 0;
                *c = Cell {
                    s: if first { ch.to_string() } else { String::new() },
                    style,
                    used: true,
                    owners: if first { vec![owner] } else { Vec::new() },
                };
            }
            at += w;
        }
        y
    }
}

fn luma(c: Rgb) -> i32 {
    (299 * c[0] as i32 + 587 * c[1] as i32 + 114 * c[2] as i32) / 1000
}

/// The page itself takes the editor background, as .docx text does; only fills
/// that differ from it are painted, darkened or lightened if their text would
/// vanish on them.
fn editor_backgrounds(canvas: &mut Canvas, page: Rgb) {
    for c in canvas.rows.iter_mut().flatten() {
        if c.style.bg == Some(page) {
            c.style.bg = None;
        }
        if let Some(bg) = c.style.bg {
            if c.used && (luma(c.style.fg) - luma(bg)).abs() < 60 {
                c.style.bg = Some(if luma(c.style.fg) > 128 { [48; 3] } else { [235; 3] });
            }
        }
    }
}

/// Text color on the editor background, which may be light or dark: near-black,
/// near-white and very pale or deep colors give way to the editor's own color.
fn keeps_color(c: Rgb) -> bool {
    let grey = c.iter().max().unwrap_or(&0) - c.iter().min().unwrap_or(&0) < 40;
    (35..=220).contains(&luma(c)) && !(grey && !(90..=200).contains(&luma(c)))
}

fn char_width(c: char) -> usize {
    c.width().unwrap_or(0)
}

/// Greedy word wrap; words longer than the width are split.
fn wrap(text: &[Ch], width: usize, indent: usize) -> Vec<Vec<Ch>> {
    let mut out: Vec<Vec<Ch>> = vec![Vec::new()];
    let mut used = 0;
    for word in text.split_inclusive(|c| c.0 == ' ') {
        let w: usize = word.iter().filter(|c| c.0 != ' ').map(|c| char_width(c.0)).sum();
        if used > indent && used + w > width {
            out.push(vec![(' ', word[0].1, None); indent]);
            used = indent;
        }
        for &c in word {
            let cw = char_width(c.0);
            if used + cw > width {
                if c.0 == ' ' {
                    continue;
                }
                out.push(vec![(' ', c.1, None); indent]);
                used = indent;
            }
            out.last_mut().expect("never empty").push(c);
            used += cw;
        }
    }
    for line in &mut out {
        while line.last().is_some_and(|c| c.0 == ' ') {
            line.pop();
        }
    }
    out
}

// ---- shapes ----

/// Maps the coordinates of a (grouped) shape to slide coordinates.
#[derive(Clone, Copy)]
struct Transform {
    sx: f64,
    sy: f64,
    dx: f64,
    dy: f64,
}

/// (x, y) of `first` and (x, y) of `second` inside an xfrm.
fn pair(xfrm: &Node, name: &str, a: &str, b: &str) -> Option<(f64, f64)> {
    let n = xfrm.child(name)?;
    Some((n.num(a)?, n.num(b)?))
}

fn placeholder(shape: &Node) -> Option<(&str, Option<&str>)> {
    let nv = shape.kids.iter().find(|k| k.name.starts_with("p:nv"))?;
    let ph = nv.path("p:nvPr/p:ph")?;
    Some((ph.attr("type").unwrap_or("obj"), ph.attr("idx")))
}

fn family(kind: &str) -> &str {
    match kind {
        "title" | "ctrTitle" => "title",
        "body" | "subTitle" | "obj" => "body",
        other => other,
    }
}

fn find_placeholder<'a>(tree: &'a Node, kind: &str, idx: Option<&str>) -> Option<&'a Node> {
    let shapes: Vec<&Node> = tree.path("p:cSld/p:spTree")?.kids.iter().filter(|s| placeholder(s).is_some()).collect();
    let by_idx = idx.and_then(|i| shapes.iter().find(|s| placeholder(s).is_some_and(|p| p.1 == Some(i))));
    by_idx
        .or_else(|| shapes.iter().find(|s| placeholder(s).is_some_and(|p| family(p.0) == family(kind))))
        .copied()
}

struct Slide<'a> {
    colors: Colors,
    layout: &'a Node,
    master: &'a Node,
    defaults: Option<&'a Node>,
    /// Slide size in EMU and grid size in cells.
    size: (f64, f64),
    grid: (usize, usize),
    /// Editable paragraphs of the slide: `a:p` number -> (text-view line, text).
    sources: HashMap<usize, (usize, String)>,
}

type Rect = (usize, usize, usize, usize);

impl Slide<'_> {
    fn rect(&self, xfrm: &Node, t: Transform) -> Option<Rect> {
        let (x, y) = pair(xfrm, "a:off", "x", "y")?;
        let (w, h) = pair(xfrm, "a:ext", "cx", "cy")?;
        let col = |v: f64| (v / self.size.0 * self.grid.0 as f64).round().max(0.0) as usize;
        let row = |v: f64| (v / self.size.1 * self.grid.1 as f64).round().max(0.0) as usize;
        let (left, top) = (t.dx + x * t.sx, t.dy + y * t.sy);
        let x0 = col(left).min(self.grid.0 - 1);
        let y0 = row(top).min(self.grid.1 - 1);
        Some((x0, y0, col(left + w * t.sx).saturating_sub(x0).max(1), row(top + h * t.sy).saturating_sub(y0).max(1)))
    }

    /// `decor`: master/layout pass, where placeholders are only templates.
    fn shapes(&self, canvas: &mut Canvas, tree: &Node, t: Transform, decor: bool) {
        for shape in &tree.kids {
            match shape.name.as_str() {
                "p:grpSp" => {
                    let mut inner = t;
                    if let Some(x) = shape.path("p:grpSpPr/a:xfrm") {
                        if let (Some(off), Some(ext), Some(ch_off), Some(ch_ext)) = (
                            pair(x, "a:off", "x", "y"),
                            pair(x, "a:ext", "cx", "cy"),
                            pair(x, "a:chOff", "x", "y"),
                            pair(x, "a:chExt", "cx", "cy"),
                        ) {
                            let sx = if ch_ext.0 == 0.0 { 1.0 } else { ext.0 / ch_ext.0 };
                            let sy = if ch_ext.1 == 0.0 { 1.0 } else { ext.1 / ch_ext.1 };
                            inner = Transform {
                                sx: t.sx * sx,
                                sy: t.sy * sy,
                                dx: t.dx + t.sx * (off.0 - ch_off.0 * sx),
                                dy: t.dy + t.sy * (off.1 - ch_off.1 * sy),
                            };
                        }
                    }
                    self.shapes(canvas, shape, inner, decor);
                }
                "p:sp" if !(decor && placeholder(shape).is_some()) => self.shape(canvas, shape, t, decor),
                "p:graphicFrame" => self.table(canvas, shape, t, decor),
                _ => {}
            }
        }
    }

    fn shape(&self, canvas: &mut Canvas, shape: &Node, t: Transform, decor: bool) {
        // the shape itself, then the layout and master placeholders it inherits
        let mut chain = vec![shape];
        let ph = placeholder(shape);
        if let Some((mut kind, idx)) = ph {
            if let Some(l) = find_placeholder(self.layout, kind, idx) {
                chain.push(l);
                kind = placeholder(l).map_or(kind, |p| p.0);
            }
            chain.extend(find_placeholder(self.master, kind, None));
        }
        let own = chain.iter().position(|s| s.path("p:spPr/a:xfrm").is_some());
        let Some(own) = own else { return };
        // inherited positions are already in slide coordinates
        let t = if own == 0 { t } else { Transform { sx: 1.0, sy: 1.0, dx: 0.0, dy: 0.0 } };
        let Some((x, y, w, h)) = chain[own].path("p:spPr/a:xfrm").and_then(|x| self.rect(x, t)) else { return };

        let fill = chain
            .iter()
            .find_map(|s| s.child("p:spPr").and_then(|p| self.colors.fill(p)))
            .unwrap_or_else(|| {
                let r = shape.path("p:style/a:fillRef").filter(|r| r.attr("idx") != Some("0"));
                r.and_then(|r| self.colors.of(r))
            });
        // a shape covering the slide is just its background
        let page = w * h * 10 >= self.grid.0 * self.grid.1 * 9;
        if let Some(bg) = fill.filter(|_| !page) {
            canvas.fill(x, y, w, h, bg);
        }

        let Some(body) = shape.child("p:txBody") else { return };
        // style sources for a paragraph level, most specific first
        let master_style = ph.map(|p| match family(p.0) {
            "title" => "p:titleStyle",
            "body" => "p:bodyStyle",
            _ => "p:otherStyle",
        });
        let mut lists: Vec<&Node> = chain.iter().filter_map(|s| s.path("p:txBody/a:lstStyle")).collect();
        let own_lists = lists.len();
        lists.extend(master_style.and_then(|s| self.master.child("p:txStyles")?.child(s)));
        lists.extend(self.defaults);
        let font_ref = shape.path("p:style/a:fontRef");
        let lines = self.paragraphs(body, &lists, own_lists, font_ref, w, decor);

        let anchor = chain.iter().find_map(|s| s.path("p:txBody/a:bodyPr")?.attr("anchor"));
        let spare = h.saturating_sub(lines.len());
        let mut row = y + match anchor {
            Some("ctr") => spare / 2,
            Some("b") => spare,
            _ => 0,
        };
        for (line, align, width) in lines {
            if !line.is_empty() {
                let used: usize = line.iter().map(|c| char_width(c.0)).sum();
                let pad = width.saturating_sub(used);
                let pad = match align.as_str() {
                    "ctr" => pad / 2,
                    "r" => pad,
                    _ => 0,
                };
                row = canvas.text(x + pad, row, &line);
            }
            row += 1;
        }
    }

    /// Wrapped lines of a text body, each with its alignment and box width.
    fn paragraphs(
        &self,
        body: &Node,
        lists: &[&Node],
        own_lists: usize,
        font_ref: Option<&Node>,
        width: usize,
        decor: bool,
    ) -> Vec<(Vec<Ch>, String, usize)> {
        let mut out = Vec::new();
        let mut counters = [0usize; 9];
        let text_color = self.colors.map.attr("tx1").unwrap_or("dk1");
        let default_fg = self.colors.scheme.path(&format!("a:{text_color}/a:srgbClr"))
            .and_then(|c| hex(c.attr("val")?))
            .unwrap_or([0; 3]);
        for p in body.all("a:p") {
            let ppr = p.child("a:pPr");
            let level = ppr.and_then(|n| n.attr("lvl")?.parse::<usize>().ok()).unwrap_or(0).min(8);
            let level_name = format!("a:lvl{}pPr", level + 1);
            let levels: Vec<Option<&Node>> = lists.iter().map(|l| l.child(&level_name)).collect();
            let para: Vec<&Node> = ppr.into_iter().chain(levels.iter().flatten().copied()).collect();
            let style_of = |rpr: Option<&Node>| {
                let own: Vec<&Node> = rpr
                    .into_iter()
                    .chain(ppr.and_then(|n| n.child("a:defRPr")))
                    .chain(levels.iter().take(own_lists).flatten().filter_map(|l| l.child("a:defRPr")))
                    .collect();
                let inherited: Vec<&Node> =
                    levels.iter().skip(own_lists).flatten().filter_map(|l| l.child("a:defRPr")).collect();
                let all = || own.iter().chain(&inherited);
                let flag = |k: &str| all().find_map(|n| n.attr(k));
                let color = |nodes: &[&Node]| nodes.iter().find_map(|n| self.colors.of(n.child("a:solidFill")?));
                let fg = color(&own)
                    .or_else(|| font_ref.and_then(|f| self.colors.of(f)))
                    .or_else(|| color(&inherited))
                    .unwrap_or(default_fg);
                Style {
                    b: flag("b").is_some_and(|v| v == "1" || v == "true"),
                    i: flag("i").is_some_and(|v| v == "1" || v == "true"),
                    u: flag("u").is_some_and(|v| v != "none"),
                    fg,
                    bg: None,
                }
            };
            let source = self.sources.get(&p.ord).filter(|_| !decor);
            // characters so far in the paragraph, counted like the text view
            let mut at = 0;
            let mut pieces: Vec<Vec<Ch>> = vec![Vec::new()];
            for run in &p.kids {
                match run.name.as_str() {
                    "a:br" => {
                        pieces.push(Vec::new());
                        at += 1;
                    }
                    "a:r" | "a:fld" => {
                        let style = style_of(run.child("a:rPr"));
                        let mut text = run.child("a:t").map_or_else(String::new, |t| t.text.clone());
                        let defaults = levels.iter().flatten().filter_map(|l| l.child("a:defRPr"));
                        if run.child("a:rPr").into_iter().chain(defaults).find_map(|n| n.attr("cap")) == Some("all") {
                            text = text.to_uppercase();
                        }
                        let piece = pieces.last_mut().expect("never empty");
                        // upper-casing may change the count; such runs are read-only
                        let original = run.child("a:t").map_or(0, |t| t.text.chars().count());
                        let same = original == text.chars().count();
                        piece.extend(text.chars().enumerate().map(|(k, c)| {
                            let owner = source.filter(|_| same).map(|s| (s.0, at + k));
                            (if c.is_control() { ' ' } else { c }, style, owner)
                        }));
                        at += original;
                    }
                    _ => {}
                }
            }
            let blank = pieces.iter().all(|p| p.iter().all(|c| c.0 == ' '));
            let bullet = para.iter().find_map(|n| {
                n.kids.iter().find(|k| matches!(k.name.as_str(), "a:buNone" | "a:buChar" | "a:buAutoNum"))
            });
            let mark = match bullet {
                _ if blank => None,
                Some(b) if b.name == "a:buChar" => Some("• ".to_string()),
                Some(b) if b.name == "a:buAutoNum" => {
                    counters[level] += 1;
                    Some(format!("{}. ", counters[level]))
                }
                _ => None,
            };
            if !blank && bullet.is_none_or(|b| b.name != "a:buAutoNum") {
                counters[level] = 0;
            }
            let indent = level * 2;
            if let Some(mark) = &mark {
                let style = pieces[0].first().map_or_else(|| style_of(None), |c| c.1);
                pieces[0].splice(0..0, mark.chars().map(|c| (c, style, None)));
            }
            if indent > 0 && !blank {
                let style = style_of(None);
                pieces[0].splice(0..0, std::iter::repeat_n((' ', style, None), indent));
            }
            let align = para.iter().find_map(|n| n.attr("algn")).unwrap_or("l").to_string();
            // a box narrower than its longest word is widened rather than split
            let longest = pieces
                .iter()
                .flat_map(|p| p.split(|c| c.0 == ' '))
                .map(|w| w.iter().map(|c| char_width(c.0)).sum::<usize>())
                .max()
                .unwrap_or(0);
            let hang = indent + mark.as_ref().map_or(0, |m| m.chars().count());
            let width = width.max(longest + hang).clamp(2, self.grid.0);
            for piece in &pieces {
                for line in wrap(piece, width, hang.min(width / 2)) {
                    out.push((line, align.clone(), width));
                }
            }
        }
        out
    }

    fn table(&self, canvas: &mut Canvas, frame: &Node, t: Transform, decor: bool) {
        let Some(table) = frame.path("a:graphic/a:graphicData/a:tbl") else { return };
        let Some((x, y, w, _)) = frame.child("p:xfrm").and_then(|x| self.rect(x, t)) else { return };
        let widths: Vec<f64> =
            table.child("a:tblGrid").map_or_else(Vec::new, |g| g.all("a:gridCol").filter_map(|c| c.num("w")).collect());
        let total: f64 = widths.iter().sum();
        if total <= 0.0 {
            return;
        }
        let mut edges = vec![x];
        let mut sum = 0.0;
        for width in &widths {
            sum += width;
            edges.push(x + (sum / total * w as f64).round() as usize);
        }
        // the right border must stay on the slide
        for edge in &mut edges {
            *edge = (*edge).min(self.grid.0 - 1);
        }
        let lists: Vec<&Node> = self.defaults.into_iter().collect();
        let mut top = y;
        // which edges have a vertical line in the row above
        let mut above = vec![false; edges.len()];
        for tr in table.all("a:tr") {
            let tcs: Vec<&Node> = tr.all("a:tc").collect();
            let sides: Vec<bool> = (0..edges.len())
                .map(|n| n == 0 || n + 1 == edges.len() || tcs.get(n).is_none_or(|c| c.attr("hMerge").is_none()))
                .collect();
            // columns merged with the cell above get no line over them
            let open: Vec<bool> =
                (0..widths.len()).map(|n| tcs.get(n).is_some_and(|c| c.attr("vMerge").is_some())).collect();
            canvas.rule(top, &edges, &above, &sides, &open);
            above = sides.clone();
            top += 1;
            // one row of the height goes to the border
            let min = tr.num("h").map_or(1, |h| (h / self.size.1 * self.grid.1 as f64).round() as usize);
            let min = min.saturating_sub(1).max(1);
            let mut bottom = top + min;
            let mut cells = Vec::new();
            for (n, tc) in tr.all("a:tc").enumerate() {
                if n >= widths.len() || tc.attr("hMerge").is_some() || tc.attr("vMerge").is_some() {
                    continue;
                }
                let span = tc.attr("gridSpan").and_then(|s| s.parse().ok()).unwrap_or(1usize);
                let (left, right) = (edges[n], edges[(n + span.max(1)).min(widths.len())]);
                // one column for the separator
                let inner = right.saturating_sub(left + 1).max(2);
                let lines = tc.child("a:txBody").map_or_else(Vec::new, |b| self.paragraphs(b, &lists, 0, None, inner, decor));
                cells.push((left, right, tc, lines));
            }
            for (left, right, tc, lines) in cells {
                if left >= self.grid.0 {
                    continue;
                }
                let mut row = top;
                for (line, align, width) in &lines {
                    if !line.is_empty() {
                        let pad = width.saturating_sub(line.iter().map(|c| char_width(c.0)).sum());
                        let pad = match align.as_str() {
                            "ctr" => pad / 2,
                            "r" => pad,
                            _ => 0,
                        };
                        row = canvas.text(left + 1 + pad, row, line);
                    }
                    row += 1;
                }
                bottom = bottom.max(row);
                if let Some(bg) = tc.child("a:tcPr").and_then(|p| self.colors.fill(p)).flatten() {
                    canvas.fill(left + 1, top, right.saturating_sub(left + 1), row.max(top + min) - top, bg);
                }
            }
            for r in top..bottom {
                for (&edge, _) in edges.iter().zip(&sides).filter(|e| *e.1) {
                    canvas.line(edge, r, '│');
                }
            }
            top = bottom;
        }
        if top > y {
            let below = vec![false; edges.len()];
            canvas.rule(top, &edges, &above, &below, &vec![false; widths.len()]);
        }
    }
}

fn build(path: &str, cols: usize) -> Res<View> {
    let mut zip = Zip::new(std::fs::File::open(path)?)?;
    let (text, _) = super::lines(&mut zip)?;
    let pres = load(&mut zip, "ppt/presentation.xml")?;
    let size = pres.child("p:sldSz").and_then(|s| Some((s.num("cx")?, s.num("cy")?)));
    let size = size.filter(|s| s.0 > 0.0 && s.1 > 0.0).ok_or("slide size missing")?;
    // a terminal cell is about twice as tall as it is wide
    let rows = ((cols as f64 * size.1 / size.0 / 2.0).round() as usize).clamp(1, 400);
    let rels = load(&mut zip, "ppt/_rels/presentation.xml.rels")?;
    let ids = pres.child("p:sldIdLst").map_or_else(Vec::new, |l| {
        l.all("p:sldId").filter_map(|s| s.attr("r:id").map(str::to_string)).collect()
    });

    let (mut lines, mut styles) = (Vec::new(), Vec::new());
    let mut owners: Vec<Vec<Owner>> = Vec::new();
    for (n, id) in ids.iter().enumerate() {
        let rel = rels.kids.iter().find(|r| r.attr("Id") == Some(id)).and_then(|r| r.attr("Target"));
        let part = resolve("ppt", rel.ok_or("slide relationship missing")?);
        let slide = load(&mut zip, &part)?;
        let layout_part = related(&mut zip, &part, "/slideLayout").ok_or("slide without layout")?;
        let layout = load(&mut zip, &layout_part)?;
        let master_part = related(&mut zip, &layout_part, "/slideMaster").ok_or("layout without master")?;
        let master = load(&mut zip, &master_part)?;
        let theme_part = related(&mut zip, &master_part, "/theme").ok_or("master without theme")?;
        let mut theme = load(&mut zip, &theme_part)?;
        let scheme = theme
            .kids
            .iter_mut()
            .find(|k| k.name == "a:themeElements")
            .and_then(|e| e.kids.iter().position(|k| k.name == "a:clrScheme").map(|i| e.kids.swap_remove(i)))
            .ok_or("theme without colors")?;
        let map = [&slide, &layout]
            .iter()
            .find_map(|p| p.path("p:clrMapOvr/a:overrideClrMapping"))
            .or_else(|| master.child("p:clrMap"));
        let map = Node { attrs: map.map_or_else(Vec::new, |m| m.attrs.clone()), ..Node::default() };
        let ctx = Slide {
            colors: Colors { scheme, map },
            layout: &layout,
            master: &master,
            defaults: pres.child("p:defaultTextStyle"),
            size,
            grid: (cols, rows),
            sources: text
                .iter()
                .enumerate()
                .filter_map(|(i, l)| match l {
                    Line::Text { part: p, ord, .. } if *p == part => Some((*ord, (i, l.text()))),
                    _ => None,
                })
                .collect(),
        };

        let background = [&slide, &layout, &master].iter().find_map(|p| p.path("p:cSld/p:bg")).and_then(|bg| {
            match bg.child("p:bgPr") {
                Some(props) => ctx.colors.fill(props).flatten(),
                None => ctx.colors.of(bg.child("p:bgRef")?),
            }
        });
        let style = Style { b: false, i: false, u: false, fg: [0; 3], bg: None };
        let blank = Cell { s: " ".into(), style, used: false, owners: vec![None] };
        let mut canvas = Canvas { cols, blank, rows: Vec::new() };
        canvas.row(rows - 1);
        let identity = Transform { sx: 1.0, sy: 1.0, dx: 0.0, dy: 0.0 };
        let shows_master = |n: &Node| n.attr("showMasterSp") != Some("0");
        let mut passes = Vec::new();
        if shows_master(&slide) {
            if shows_master(&layout) {
                passes.push((&master, true));
            }
            passes.push((&layout, true));
        }
        passes.push((&slide, false));
        for (part, decor) in passes {
            if let Some(tree) = part.path("p:cSld/p:spTree") {
                ctx.shapes(&mut canvas, tree, identity, decor);
            }
        }

        editor_backgrounds(&mut canvas, background.unwrap_or([255; 3]));

        // A paragraph is editable only if all of it is on screen and its text
        // is exactly what the text view holds.
        let drawn: HashSet<(usize, usize)> =
            canvas.rows.iter().flatten().flat_map(|c| c.owners.iter().flatten().copied()).collect();
        let mut tree = vec![&slide];
        let mut readonly: HashSet<usize> = ctx.sources.values().map(|s| s.0).collect();
        while let Some(node) = tree.pop() {
            tree.extend(&node.kids);
            let Some((line, wanted)) = ctx.sources.get(&node.ord).filter(|_| node.name == "a:p") else { continue };
            let visible = wanted.chars().enumerate().all(|(i, c)| c.is_whitespace() || drawn.contains(&(*line, i)));
            if source_text(node) == *wanted && visible {
                readonly.remove(line);
            }
        }

        lines.push(format!("═══ Slide {} ═══", n + 1));
        owners.push(Vec::new());
        for row in canvas.rows {
            let mut line = String::new();
            let mut chars = Vec::new();
            let mut run: Option<(usize, Style)> = None;
            let mut emit = |from: usize, to: usize, s: Style, line_no: usize| {
                let rgb = |c: Rgb| format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2]);
                let fg = if s.bg.is_some() || keeps_color(s.fg) { rgb(s.fg) } else { "-".into() };
                let bg = s.bg.map_or_else(|| "-".into(), rgb);
                styles.push(format!(
                    "{line_no} {from} {} {} {} {} {fg} {bg}",
                    to - from, u8::from(s.b), u8::from(s.i), u8::from(s.u)
                ));
            };
            for cell in &row {
                if run.is_none_or(|r| r.1 != cell.style) {
                    if let Some((from, s)) = run {
                        emit(from, line.len(), s, lines.len() + 1);
                    }
                    run = Some((line.len(), cell.style));
                }
                line.push_str(&cell.s);
                chars.extend(cell.owners.iter().map(|o| o.filter(|o| !readonly.contains(&o.0))));
            }
            if let Some((from, s)) = run {
                emit(from, line.len(), s, lines.len() + 1);
            }
            lines.push(line);
            owners.push(chars);
        }
        lines.push(String::new());
        owners.push(Vec::new());
    }
    Ok(View { text, lines, owners, styles })
}

struct View {
    /// The text view (what `pptx open` prints).
    text: Vec<Line>,
    /// The drawn lines and, per character, where it comes from.
    lines: Vec<String>,
    owners: Vec<Vec<Owner>>,
    styles: Vec<String>,
}

/// The paragraph's text as the text view builds it.
fn source_text(p: &Node) -> String {
    p.kids
        .iter()
        .map(|k| match k.name.as_str() {
            "a:br" => BREAK.to_string(),
            "a:r" | "a:fld" => {
                k.child("a:t").map_or_else(String::new, |t| t.text.replace(['\n', '\r'], &BREAK.to_string()))
            }
            _ => String::new(),
        })
        .collect()
}

pub fn columns(arg: &str) -> Res<usize> {
    Ok(arg.parse::<usize>()?.clamp(40, 400))
}

fn print(view: &View) -> Res<()> {
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    let all = view.lines.iter().map(String::as_str).chain(["@@STYLE@@"]);
    for l in all.chain(view.styles.iter().map(String::as_str)) {
        writeln!(out, "{l}")?;
    }
    Ok(())
}

pub fn render(path: &str, cols: usize) -> Res<()> {
    print(&build(path, cols)?)
}

/// Replacement of the characters `from..to` of a text-view line.
struct Change {
    line: usize,
    from: usize,
    to: usize,
    text: String,
}

/// What the user did to one drawn row, as a change of paragraph text.
/// ponytail: one changed span per row (and `edit()` merges the rows of one
/// paragraph into one span); diff properly if saving between edits gets old.
fn row_change(old: &[char], owners: &[Owner], new: &[char]) -> Result<Option<Change>, (usize, &'static str)> {
    let pre = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suf = old[pre..].iter().rev().zip(new[pre..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (mut p, mut q) = (pre, old.len() - suf);
    let mut ins: Vec<char> = new[pre..new.len() - suf].to_vec();
    if p == q && ins.is_empty() {
        return Ok(None);
    }
    let owner = |i: usize| owners.get(i).copied().flatten();
    // blank cells after a block are layout only (`D`, `dw`, typing past the end)
    while q > p && owner(q - 1).is_none() && old[q - 1].is_whitespace() {
        q -= 1;
    }
    // Repeated characters (mostly spaces) make the position ambiguous: slide it
    // left until it rests on a block.
    if p == q {
        while p > 0 && owner(p - 1).is_none() && owner(p).is_none() && ins.last() == Some(&old[p - 1]) {
            ins.rotate_right(1);
            p -= 1;
            q -= 1;
        }
    } else if ins.is_empty() {
        while p > 0 && old[p - 1] == old[q - 1] && (p..q).any(|i| owner(i).is_none()) {
            p -= 1;
            q -= 1;
        }
    }
    // a word typed one blank after a block continues it
    if p == q && p >= 2 && owner(p).is_none() && owner(p - 1).is_none() && owner(p - 2).is_some() && old[p - 1] == ' ' {
        ins.insert(0, ' ');
        p -= 1;
        q -= 1;
    }
    let text: String = ins.iter().collect();
    if p < q {
        let Some((line, from)) = owner(p) else { return Err((p, "this text is not editable here")) };
        if (p..q).any(|i| owner(i).is_none_or(|o| o.0 != line)) {
            return Err((p, "the change covers more than one block, or a bullet, background or read-only text"));
        }
        let to = owner(q - 1).map_or(from, |o| o.1 + 1);
        return Ok(Some(Change { line, from, to, text }));
    }
    let left = p.checked_sub(1).and_then(owner).map(|o| (o.0, o.1 + 1));
    match left.or_else(|| owner(p)) {
        Some((line, at)) => Ok(Some(Change { line, from: at, to: at, text })),
        // only blank space moved
        None if text.trim().is_empty() => Ok(None),
        None => Err((p, "text typed in empty space, next to a bullet, or in read-only (layout, field) text")),
    }
}

pub fn save(path: &str, cols: usize, canvas: &str, out: &str) -> Res<()> {
    let view = build(path, cols)?;
    let input = std::fs::read_to_string(canvas)?;
    let new: Vec<&str> = input.strip_suffix('\n').unwrap_or(&input).split('\n').collect();
    if new.len() != view.lines.len() {
        return Err(format!("NOT saved: {} rows expected, got {} (rows cannot be added or removed)", view.lines.len(), new.len()).into());
    }
    let mut changes = Vec::new();
    for (row, (old, now)) in view.lines.iter().zip(&new).enumerate() {
        if old == now {
            continue;
        }
        let old: Vec<char> = old.chars().collect();
        let now: Vec<char> = now.chars().collect();
        let change = row_change(&old, &view.owners[row], &now)
            .map_err(|(col, why)| format!("NOT saved: row {} col {}: {why}", row + 1, col + 1))?;
        changes.extend(change);
    }
    let mut text: Vec<Vec<char>> = view.text.iter().map(|l| l.text().chars().collect()).collect();
    // from the end, so earlier positions stay valid
    changes.sort_by_key(|c| std::cmp::Reverse((c.line, c.from)));
    for c in changes {
        text[c.line].splice(c.from..c.to, c.text.chars());
    }
    let text: Vec<String> = text.into_iter().map(|l| l.into_iter().collect()).collect();
    let text: Vec<&str> = text.iter().map(String::as_str).collect();
    super::save_lines(path, &text, out)?;
    print(&build(out, cols)?)
}
