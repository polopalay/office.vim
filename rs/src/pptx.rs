//! `pptx open <file>`                  -> print slide text, one paragraph per line
//! `pptx save <file> <text> [out]`     -> write edited lines back, print the new text
//! `pptx render <file> <cols>`         -> positioned slide view (see `preview.rs`)
//! `pptx savecanvas <file> <cols> <canvas> [out]` -> save an edited slide view
//!
//! No line map is stored: save re-reads the original file, rebuilds the same
//! line list and compares by position. Only changed `<a:t>` contents are
//! spliced into the XML; every other byte and zip entry is copied as is.
//! ponytail: assumes the standard `a:`/`p:`/`r:` prefixes (PowerPoint,
//! LibreOffice, Google Slides); resolve namespaces if another producer differs.

mod preview;

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Cursor, Read, Write};
use std::ops::Range;
use std::process::ExitCode;
use zip::write::FileOptions;
use zip::{ZipArchive, ZipWriter};

type Res<T> = Result<T, Box<dyn std::error::Error>>;
type Zip = ZipArchive<File>;

/// Shown in place of `<a:br/>` (soft line break).
const BREAK: char = '\u{2028}';

struct Seg {
    text: String,
    /// Byte range to overwrite; None = read-only (break, field).
    span: Option<Range<usize>>,
    /// `<a:t/>`: the replacement must include the tags.
    empty_tag: bool,
}

type Para = Vec<Seg>;

enum Line {
    Marker(String),
    /// `ord`: number of the `a:p` within its part (outside mc:Fallback).
    Text { part: String, ord: usize, segs: Para },
}

impl Line {
    fn text(&self) -> String {
        match self {
            Line::Marker(m) => m.clone(),
            Line::Text { segs, .. } => segs.iter().map(|s| s.text.as_str()).collect(),
        }
    }
}

/// Paragraphs that hold at least one editable run, in document order.
fn paragraphs(xml: &str) -> Res<Vec<(usize, Para)>> {
    let bom = if xml.starts_with('\u{feff}') { 3 } else { 0 };
    let mut reader = Reader::from_str(&xml[bom..]);
    let mut out = Vec::new();
    let mut para: Option<Para> = None;
    let (mut in_field, mut fallback) = (false, 0usize);
    let mut count = 0;
    loop {
        let before = reader.buffer_position() + bom;
        match reader.read_event()? {
            Event::Eof => break,
            // mc:Fallback repeats the text of mc:Choice.
            Event::Start(e) if e.name().as_ref() == b"mc:Fallback" => fallback += 1,
            Event::End(e) if e.name().as_ref() == b"mc:Fallback" => fallback -= 1,
            _ if fallback > 0 => {}
            Event::Start(e) => match e.name().as_ref() {
                b"a:p" => {
                    para = Some(Vec::new());
                    count += 1;
                }
                b"a:fld" => in_field = true,
                b"a:t" => {
                    let start = reader.buffer_position() + bom;
                    let mut end = start;
                    loop {
                        let pos = reader.buffer_position() + bom;
                        match reader.read_event()? {
                            Event::End(t) if t.name().as_ref() == b"a:t" => {
                                end = pos;
                                break;
                            }
                            Event::Eof => break,
                            _ => {}
                        }
                    }
                    if let Some(p) = para.as_mut() {
                        let raw = &xml[start..end];
                        let text = quick_xml::escape::unescape(raw)?;
                        let fixed = in_field || raw.contains('<') || text.contains(['\n', '\r']);
                        p.push(Seg {
                            text: text.replace(['\n', '\r'], &BREAK.to_string()),
                            span: (!fixed).then_some(start..end),
                            empty_tag: false,
                        });
                    }
                }
                _ => {}
            },
            Event::Empty(e) if e.name().as_ref() == b"a:p" => count += 1,
            Event::Empty(e) => {
                if let Some(p) = para.as_mut() {
                    match e.name().as_ref() {
                        b"a:br" => p.push(Seg { text: BREAK.to_string(), span: None, empty_tag: false }),
                        b"a:t" => p.push(Seg {
                            text: String::new(),
                            span: (!in_field).then(|| before..reader.buffer_position() + bom),
                            empty_tag: true,
                        }),
                        _ => {}
                    }
                }
            }
            Event::End(e) => match e.name().as_ref() {
                b"a:fld" => in_field = false,
                b"a:p" => {
                    if let Some(p) = para.take() {
                        if p.iter().any(|s| s.span.is_some()) {
                            out.push((count - 1, p));
                        }
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    Ok(out)
}

/// Splice for one edited paragraph: the changed middle goes into the run where
/// it starts, so the formatting of the untouched runs is kept.
/// ponytail: one changed span per line; two separate edits on a line merge into
/// one (formatting in between is lost, refused across a break/field). Use a real
/// diff if that bites.
fn edit(segs: &[Seg], new: &str) -> Result<Vec<(Range<usize>, String)>, &'static str> {
    let old: Vec<char> = segs.iter().flat_map(|s| s.text.chars()).collect();
    let new: Vec<char> = new.chars().collect();
    let pre = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let suf = old[pre..].iter().rev().zip(new[pre..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (from, to) = (pre, old.len() - suf);
    let ins: String = new[pre..new.len() - suf].iter().collect();
    if ins.chars().any(|c| c == BREAK || (c < ' ' && c != '\t') || c == '\u{fffe}' || c == '\u{ffff}') {
        return Err("line breaks and control characters cannot be added");
    }
    let mut at = 0;
    let ranges: Vec<Range<usize>> = segs
        .iter()
        .map(|s| {
            let r = at..at + s.text.chars().count();
            at = r.end;
            r
        })
        .collect();
    if segs.iter().zip(&ranges).any(|(s, r)| s.span.is_none() && r.start < to && from < r.end) {
        return Err("the edit removes a line break or an automatic field (date, slide number)");
    }
    let target = segs
        .iter()
        .zip(&ranges)
        .position(|(s, r)| s.span.is_some() && r.start <= from && from <= r.end)
        .ok_or("text cannot be inserted inside or between line breaks / fields")?;
    let mut out = Vec::new();
    for (i, (s, r)) in segs.iter().zip(&ranges).enumerate() {
        let Some(span) = &s.span else { continue };
        let cut = from.max(r.start)..to.min(r.end);
        if i != target && cut.is_empty() {
            continue;
        }
        let chars: Vec<char> = s.text.chars().collect();
        let keep_before = from.saturating_sub(r.start).min(chars.len());
        let keep_after = to.saturating_sub(r.start).min(chars.len());
        let mut text: String = chars[..keep_before].iter().collect();
        if i == target {
            text.push_str(&ins);
        }
        text.extend(&chars[keep_after..]);
        let mut xml = quick_xml::escape::partial_escape(&text).into_owned();
        if s.empty_tag {
            xml = format!("<a:t>{xml}</a:t>");
        }
        out.push((span.clone(), xml));
    }
    Ok(out)
}

fn read_part(zip: &mut Zip, name: &str) -> Res<String> {
    let mut s = String::new();
    zip.by_name(name).map_err(|e| format!("{name}: {e}"))?.read_to_string(&mut s)?;
    Ok(s)
}

/// Every start/empty tag called `name`, as an attribute map.
fn elements(xml: &str, name: &str) -> Res<Vec<HashMap<String, String>>> {
    let mut reader = Reader::from_str(xml.trim_start_matches('\u{feff}'));
    let mut out = Vec::new();
    loop {
        match reader.read_event()? {
            Event::Eof => return Ok(out),
            Event::Start(e) | Event::Empty(e) if e.name().as_ref() == name.as_bytes() => out.push(attributes(&e)?),
            _ => {}
        }
    }
}

fn attributes(e: &BytesStart) -> Res<HashMap<String, String>> {
    let mut map = HashMap::new();
    for a in e.attributes() {
        let a = a?;
        map.insert(String::from_utf8_lossy(a.key.as_ref()).into_owned(), a.unescape_value()?.into_owned());
    }
    Ok(map)
}

/// Resolve a relationship target against the folder of the source part.
fn resolve(dir: &str, target: &str) -> String {
    let mut parts: Vec<&str> = if target.starts_with('/') { Vec::new() } else { dir.split('/').collect() };
    for p in target.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

fn lines(zip: &mut Zip) -> Res<(Vec<Line>, HashMap<String, String>)> {
    let pres = read_part(zip, "ppt/presentation.xml")?;
    let rels = elements(&read_part(zip, "ppt/_rels/presentation.xml.rels")?, "Relationship")?;
    let (mut out, mut parts) = (Vec::new(), HashMap::new());
    // Display order comes from sldIdLst, not from the file names.
    for (n, id) in elements(&pres, "p:sldId")?.iter().enumerate() {
        let rid = id.get("r:id").ok_or("slide without r:id")?;
        let target = rels.iter().find(|r| r.get("Id") == Some(rid)).and_then(|r| r.get("Target"));
        let slide = resolve("ppt", target.ok_or("slide relationship missing")?);
        out.push(Line::Marker(format!("═══ Slide {} ═══", n + 1)));
        let mut todo = vec![(slide.clone(), None)];
        let (dir, file) = slide.rsplit_once('/').ok_or("bad slide path")?;
        if let Ok(xml) = read_part(zip, &format!("{dir}/_rels/{file}.rels")) {
            for r in elements(&xml, "Relationship")? {
                if r.get("Type").is_some_and(|t| t.ends_with("/notesSlide")) {
                    if let Some(t) = r.get("Target") {
                        todo.push((resolve(dir, t), Some("─── Notes ───")));
                    }
                }
            }
        }
        for (part, header) in todo {
            let xml = read_part(zip, &part)?;
            let paras = paragraphs(&xml)?;
            if let (Some(h), false) = (header, paras.is_empty()) {
                out.push(Line::Marker(h.to_string()));
            }
            out.extend(paras.into_iter().map(|(ord, segs)| Line::Text { part: part.clone(), ord, segs }));
            parts.insert(part, xml);
        }
    }
    Ok((out, parts))
}

fn open(path: &str) -> Res<()> {
    let (lines, _) = lines(&mut ZipArchive::new(File::open(path)?)?)?;
    let mut stdout = std::io::stdout().lock();
    for l in lines {
        writeln!(stdout, "{}", l.text())?;
    }
    Ok(())
}

fn save(path: &str, text_file: &str, out: &str) -> Res<()> {
    let text = std::fs::read_to_string(text_file)?;
    let new: Vec<&str> = text.strip_suffix('\n').unwrap_or(&text).split('\n').collect();
    save_lines(path, &new, out)?;
    open(out)
}

/// Write the edited text-view lines to `out`. This is the only code writing XML.
fn save_lines(path: &str, new: &[&str], out: &str) -> Res<()> {
    let mut zip = ZipArchive::new(File::open(path)?)?;
    let (old, mut parts) = lines(&mut zip)?;

    let mut splices: HashMap<&str, Vec<(Range<usize>, String)>> = HashMap::new();
    for (i, line) in old.iter().enumerate() {
        let Some(&now) = new.get(i) else { break };
        if line.text() == now {
            continue;
        }
        match line {
            Line::Marker(m) => {
                return Err(format!("NOT saved: line {} must stay \"{m}\" (adding/removing lines is not supported)", i + 1).into())
            }
            Line::Text { part, segs, .. } => splices
                .entry(part)
                .or_default()
                .extend(edit(segs, now).map_err(|e| {
                    let old: String = line.text().chars().take(40).collect();
                    format!("NOT saved: in \"{old}\": {e}")
                })?),
        }
    }
    if old.len() != new.len() {
        return Err(format!("NOT saved: {} lines expected, got {} (adding/removing lines is not supported)", old.len(), new.len()).into());
    }

    let changed: Vec<String> = splices.keys().map(|k| k.to_string()).collect();
    for (part, mut edits) in splices {
        let xml = parts.get_mut(part).ok_or("part vanished")?;
        edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        for (range, s) in edits {
            xml.replace_range(range, &s);
        }
    }
    if !changed.is_empty() || out != path {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..zip.len() {
            let entry = zip.by_index_raw(i)?;
            if !changed.iter().any(|c| c == entry.name()) {
                writer.raw_copy_file(entry)?;
            }
        }
        for name in &changed {
            writer.start_file(name.as_str(), FileOptions::default())?;
            writer.write_all(parts[name].as_bytes())?;
        }
        atomic_write(out, path, &writer.finish()?.into_inner())?;
    }
    Ok(())
}

/// Temp file + rename; follows symlinks and keeps the permissions of the file
/// being replaced (or of the source file for a new one).
fn atomic_write(out: &str, source: &str, bytes: &[u8]) -> Res<()> {
    let target = std::fs::canonicalize(out).unwrap_or_else(|_| out.into());
    let perms = std::fs::metadata(&target).or_else(|_| std::fs::metadata(source))?.permissions();
    let mut tmp = target.clone().into_os_string();
    tmp.push(format!(".tmp{}", std::process::id()));
    let write = || -> std::io::Result<()> {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.set_permissions(perms)?;
        std::fs::rename(&tmp, &target)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.into()
    })
}

pub fn main(args: Vec<String>) -> ExitCode {
    let args: Vec<&str> = args.iter().skip(1).map(String::as_str).collect();
    let result = match args[..] {
        ["open", file] => open(file),
        ["save", file, text] => save(file, text, file),
        ["save", file, text, out] => save(file, text, out),
        ["render", file, cols] => preview::columns(cols).and_then(|c| preview::render(file, c)),
        ["savecanvas", file, cols, canvas] => preview::columns(cols).and_then(|c| preview::save(file, c, canvas, file)),
        ["savecanvas", file, cols, canvas, out] => preview::columns(cols).and_then(|c| preview::save(file, c, canvas, out)),
        _ => Err("usage: pptx open <file> | save <file> <text> [out] | render <file> <cols> | savecanvas <file> <cols> <canvas> [out]".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}
