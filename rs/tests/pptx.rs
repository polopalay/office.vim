use std::io::{Read, Write};
use std::process::Command;

fn run(args: &[&str]) -> (bool, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_office")).arg("pptx").args(args).output().unwrap();
    let out = if o.status.success() { o.stdout } else { o.stderr };
    (o.status.success(), String::from_utf8(out).unwrap())
}

fn entry(path: &str, name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut s = String::new();
    zip.by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

const FIRST: &str = r#"<p:sld><a:p><a:r><a:rPr b="1"/><a:t>Xin </a:t></a:r><a:r><a:t>chào &amp; bạn</a:t></a:r><a:br/><a:r><a:t/></a:r></a:p><a:p><a:endParaRPr/></a:p><a:tbl><a:p><a:fld type="slidenum"><a:t>1</a:t></a:fld><a:r><a:t> ô</a:t></a:r></a:p></a:tbl></p:sld>"#;

#[test]
fn view_edit_and_refuse() {
    let dir = env!("CARGO_TARGET_TMPDIR");
    let (file, txt, copy) = (format!("{dir}/t.pptx"), format!("{dir}/t.txt"), format!("{dir}/copy.pptx"));
    let _ = std::fs::remove_file(&copy);
    let mut zw = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
    for (name, body) in [
        // slide2.xml is displayed first
        ("ppt/presentation.xml", r#"<p:presentation><p:sldIdLst><p:sldId id="256" r:id="rId2"/><p:sldId id="257" r:id="rId1"/></p:sldIdLst></p:presentation>"#),
        ("ppt/_rels/presentation.xml.rels", r#"<Relationships><Relationship Id="rId1" Target="slides/slide1.xml"/><Relationship Id="rId2" Target="/ppt/slides/slide2.xml"/></Relationships>"#),
        ("ppt/slides/slide1.xml", "<p:sld><a:p><a:r><a:t>second</a:t></a:r></a:p></p:sld>"),
        ("ppt/slides/slide2.xml", FIRST),
        ("ppt/slides/_rels/slide2.xml.rels", r#"<Relationships><Relationship Id="rId1" Type="x/notesSlide" Target="../notesSlides/notesSlide1.xml"/></Relationships>"#),
        ("ppt/notesSlides/notesSlide1.xml", "<p:notes><a:p><a:r><a:t>note</a:t></a:r></a:p></p:notes>"),
    ] {
        zw.start_file(name, zip::write::FileOptions::default()).unwrap();
        zw.write_all(body.as_bytes()).unwrap();
    }
    zw.finish().unwrap();

    let (ok, text) = run(&["open", &file]);
    assert!(ok, "{text}");
    assert_eq!(text, "═══ Slide 1 ═══\nXin chào & bạn\u{2028}\n1 ô\n─── Notes ───\nnote\n═══ Slide 2 ═══\nsecond\n");

    let before = std::fs::read(&file).unwrap();
    std::fs::write(&txt, &text).unwrap();
    assert!(run(&["save", &file, &txt]).0);
    assert_eq!(std::fs::read(&file).unwrap(), before, "unchanged save must not rewrite");

    for bad in [
        text.replace("note\n", ""),
        text.replace("note\n", "note\nmore\n"),
        text.replace("Slide 2", "Slide 9"),
        text.replace('\u{2028}', " "),
        text.replace("1 ô", "2 ô"),
    ] {
        std::fs::write(&txt, bad).unwrap();
        let (ok, msg) = run(&["save", &file, &txt]);
        assert!(!ok && msg.starts_with("NOT saved"), "{msg}");
        assert_eq!(std::fs::read(&file).unwrap(), before);
    }

    let edited = text.replace("bạn\u{2028}", "bạn\u{2028}!").replace("1 ô", "1 ô mới").replace("note", "");
    std::fs::write(&txt, &edited).unwrap();
    let (ok, out) = run(&["save", &file, &txt, &copy]);
    assert!(ok, "{out}");
    assert_eq!(out, edited);
    assert_eq!(std::fs::read(&file).unwrap(), before, "save-as must not touch the source");
    let expected = FIRST
        .replace("<a:t/>", "<a:t>!</a:t>")
        .replace("> ô<", "> ô mới<");
    assert_eq!(entry(&copy, "ppt/slides/slide2.xml"), expected);
    assert_eq!(entry(&copy, "ppt/slides/slide1.xml"), entry(&file, "ppt/slides/slide1.xml"));

    // markup characters are escaped; untouched runs keep their formatting
    std::fs::write(&txt, edited.replace("& bạn", "& <các> bạn")).unwrap();
    let (ok, out) = run(&["save", &copy, &txt]);
    assert!(ok, "{out}");
    assert_eq!(entry(&copy, "ppt/slides/slide2.xml"), expected.replace("chào &amp; bạn", "chào &amp; &lt;các&gt; bạn"));
}

#[test]
fn render_positions_and_styles() {
    let file = format!("{}/r.pptx", env!("CARGO_TARGET_TMPDIR"));
    // 40 x 10 cells: one cell is 100 x 200 EMU
    let off = |x: u32, y: u32, w: u32, h: u32| format!(r#"<a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/>"#);
    let slide = format!(
        r#"<p:sld><p:cSld><p:spTree>
        <p:sp><p:nvSpPr><p:nvPr><p:ph type="ctrTitle"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:p><a:r><a:t>Tiêu đề</a:t></a:r></a:p></p:txBody></p:sp>
        <p:grpSp><p:grpSpPr><a:xfrm>{}<a:chOff x="0" y="0"/><a:chExt cx="1000" cy="400"/></a:xfrm></p:grpSpPr>
          <p:sp><p:spPr><a:xfrm>{}</a:xfrm></p:spPr><p:txBody><a:p><a:r><a:rPr b="1"><a:solidFill><a:schemeClr val="accent1"/></a:solidFill></a:rPr><a:t>đậm</a:t></a:r><a:r><a:rPr i="1"/><a:t> nghiêng</a:t></a:r></a:p></p:txBody></p:sp>
        </p:grpSp></p:spTree></p:cSld></p:sld>"#,
        off(1000, 1000, 2000, 800),
        off(0, 0, 1000, 400),
    );
    let layout = format!(
        r#"<p:sldLayout><p:cSld><p:spTree><p:sp><p:nvSpPr><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm>{}</a:xfrm></p:spPr></p:sp></p:spTree></p:cSld></p:sldLayout>"#,
        off(500, 200, 3000, 200),
    );
    let rel = |kind: &str, target: &str| {
        format!(r#"<Relationships><Relationship Id="rId1" Type="x/{kind}" Target="{target}"/></Relationships>"#)
    };
    let mut zw = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
    for (name, body) in [
        ("ppt/presentation.xml", r#"<p:presentation><p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst><p:sldSz cx="4000" cy="2000"/></p:presentation>"#.to_string()),
        ("ppt/_rels/presentation.xml.rels", rel("slide", "slides/slide1.xml")),
        ("ppt/slides/slide1.xml", slide),
        ("ppt/slides/_rels/slide1.xml.rels", rel("slideLayout", "../slideLayouts/l.xml")),
        ("ppt/slideLayouts/l.xml", layout),
        ("ppt/slideLayouts/_rels/l.xml.rels", rel("slideMaster", "../slideMasters/m.xml")),
        ("ppt/slideMasters/m.xml", r#"<p:sldMaster><p:clrMap tx1="dk1"/></p:sldMaster>"#.to_string()),
        ("ppt/slideMasters/_rels/m.xml.rels", rel("theme", "../theme/t.xml")),
        ("ppt/theme/t.xml", r#"<a:theme><a:themeElements><a:clrScheme><a:dk1><a:srgbClr val="000000"/></a:dk1><a:accent1><a:srgbClr val="C00000"/></a:accent1></a:clrScheme></a:themeElements></a:theme>"#.to_string()),
    ] {
        zw.start_file(name, zip::write::FileOptions::default()).unwrap();
        zw.write_all(body.as_bytes()).unwrap();
    }
    zw.finish().unwrap();

    let (ok, out) = run(&["render", &file, "40"]);
    assert!(ok, "{out}");
    let (canvas, styles) = out.split_once("\n@@STYLE@@\n").unwrap();
    let lines: Vec<&str> = canvas.split('\n').collect();
    // line 0 is the slide marker; title from the layout at column 5, row 1
    assert_eq!(lines[2].find("Tiêu đề"), Some(5));
    // group maps the child to column 10, row 5, twice its child size
    assert_eq!(lines[6].find("đậm nghiêng"), Some(10));
    // byte offsets: "đậm" is 6 bytes
    assert!(styles.contains("\n7 10 6 1 0 0 C00000 -\n"), "{styles}");
    assert!(styles.contains(" 0 1 0 - -\n"), "{styles}");
}

#[test]
fn edit_on_the_slide_view() {
    let dir = env!("CARGO_TARGET_TMPDIR");
    let (file, canvas, copy) = (format!("{dir}/c.pptx"), format!("{dir}/c.txt"), format!("{dir}/c2.pptx"));
    let shape = |x: u32, y: u32, w: u32, body: &str| {
        format!(r#"<p:sp><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="200"/></a:xfrm></p:spPr><p:txBody>{body}</p:txBody></p:sp>"#)
    };
    let slide = format!(
        "<p:sld><p:cSld><p:spTree>{}{}{}</p:spTree></p:cSld></p:sld>",
        shape(0, 0, 1500, r#"<a:p><a:pPr><a:buChar char="•"/></a:pPr><a:r><a:rPr b="1"/><a:t>một hai </a:t></a:r><a:r><a:t>ba bốn năm sáu</a:t></a:r></a:p>"#),
        shape(0, 1200, 1000, "<a:p><a:r><a:t>trái</a:t></a:r></a:p>"),
        shape(2500, 1200, 1000, "<a:p><a:r><a:t>phải</a:t></a:r></a:p>"),
    );
    let master = format!(
        r#"<p:sldMaster><p:cSld><p:spTree>{}</p:spTree></p:cSld><p:clrMap tx1="dk1"/></p:sldMaster>"#,
        shape(0, 1600, 1000, "<a:p><a:r><a:t>chân trang</a:t></a:r></a:p>")
    );
    let rel = |kind: &str, target: &str| {
        format!(r#"<Relationships><Relationship Id="rId1" Type="x/{kind}" Target="{target}"/></Relationships>"#)
    };
    let mut zw = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
    for (name, body) in [
        ("ppt/presentation.xml", r#"<p:presentation><p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst><p:sldSz cx="4000" cy="2000"/></p:presentation>"#.to_string()),
        ("ppt/_rels/presentation.xml.rels", rel("slide", "slides/slide1.xml")),
        ("ppt/slides/slide1.xml", slide.clone()),
        ("ppt/slides/_rels/slide1.xml.rels", rel("slideLayout", "../slideLayouts/l.xml")),
        ("ppt/slideLayouts/l.xml", "<p:sldLayout/>".to_string()),
        ("ppt/slideLayouts/_rels/l.xml.rels", rel("slideMaster", "../slideMasters/m.xml")),
        ("ppt/slideMasters/m.xml", master),
        ("ppt/slideMasters/_rels/m.xml.rels", rel("theme", "../theme/t.xml")),
        ("ppt/theme/t.xml", r#"<a:theme><a:themeElements><a:clrScheme><a:dk1><a:srgbClr val="000000"/></a:dk1></a:clrScheme></a:themeElements></a:theme>"#.to_string()),
    ] {
        zw.start_file(name, zip::write::FileOptions::default()).unwrap();
        zw.write_all(body.as_bytes()).unwrap();
    }
    zw.finish().unwrap();
    let (ok, out) = run(&["render", &file, "40"]);
    assert!(ok, "{out}");
    let drawn = out.split_once("\n@@STYLE@@\n").unwrap().0.to_string() + "\n";
    // the bullet paragraph wraps in its 15 columns
    assert!(drawn.contains("• một hai ba") && drawn.contains("  bốn năm sáu"), "{drawn}");
    let before = std::fs::read(&file).unwrap();
    let save = |text: String| {
        std::fs::write(&canvas, text).unwrap();
        run(&["savecanvas", &file, "40", &canvas, &copy])
    };

    std::fs::write(&canvas, &drawn).unwrap();
    assert!(run(&["savecanvas", &file, "40", &canvas]).0);
    assert_eq!(std::fs::read(&file).unwrap(), before, "unchanged view must not rewrite");

    for bad in [
        drawn.replacen(&format!("\n{}\n", " ".repeat(40)), &format!("\n      lạc{}\n", " ".repeat(34)), 1),
        drawn.replace('•', "*"),
        drawn.replace("chân trang", "chân trang mới"),
        drawn.replace("trái", "T").replace("phải", "P"),
        drawn.replacen('\n', "\n\n", 1),
        drawn.replace("Slide 1", "Slide 2"),
    ] {
        assert_ne!(bad, drawn);
        let (ok, msg) = save(bad);
        assert!(!ok && msg.starts_with("NOT saved"), "{msg}");
        assert_eq!(std::fs::read(&file).unwrap(), before);
    }

    // deletes that also take blank cells, and typing over them
    let row = drawn.lines().find(|l| l.contains("trái")).unwrap();
    let until_next = &row[..row.find("phải").unwrap()];
    let first = drawn.lines().find(|l| l.contains("một")).unwrap();
    for (edited, old, new) in [
        (drawn.replace(until_next, ""), ">trái<", "><"),
        (drawn.replace(first, &first[..first.find(" hai").unwrap()]), "một hai ba bốn", "một bốn"),
        (drawn.replace(row, &row.replacen("trái      ", "trái nhé  ", 1)), ">trái<", ">trái nhé<"),
    ] {
        assert_ne!(edited, drawn);
        let (ok, msg) = save(edited);
        assert!(ok, "{msg}");
        let got = entry(&copy, "ppt/slides/slide1.xml");
        let text = |x: &str| x.replace("</a:t></a:r><a:r><a:t>", "");
        if old.starts_with('>') {
            assert_eq!(got, slide.replace(old, new));
        } else {
            assert!(text(&got).contains("<a:t>một </a:t>") || got.contains(">một <"), "{got}");
            assert!(got.contains("bốn năm sáu") && !got.contains("hai"), "{got}");
        }
    }

    // `D` right after a bullet
    let (ok, msg) = save(drawn.replace(first, &first[..first.find("một").unwrap()]));
    assert!(ok, "{msg}");
    let got = entry(&copy, "ppt/slides/slide1.xml");
    assert!(!got.contains("một") && got.contains("bốn năm sáu"), "{got}");

    // second wrapped row, end of a block, start of a block
    for (from, to, old, new) in [
        ("năm", "NĂM", "ba bốn năm sáu", "ba bốn NĂM sáu"),
        ("sáu", "sáu bảy", "ba bốn năm sáu", "ba bốn năm sáu bảy"),
        ("trái", "trái rồi", ">trái<", ">trái rồi<"),
        ("phải", "bên phải", ">phải<", ">bên phải<"),
    ] {
        let (ok, msg) = save(drawn.replace(from, to));
        assert!(ok, "{msg}");
        assert_eq!(entry(&copy, "ppt/slides/slide1.xml"), slide.replace(old, new), "{from} -> {to}");
    }
}

#[test]
fn table_borders() {
    let file = format!("{}/b.pptx", env!("CARGO_TARGET_TMPDIR"));
    let cell = |attr: &str, text: &str| format!("<a:tc{attr}><a:txBody><a:p><a:r><a:t>{text}</a:t></a:r></a:p></a:txBody></a:tc>");
    // first row merged across both columns; the table reaches the right edge
    let slide = format!(
        r#"<p:sld><p:cSld><p:spTree><p:graphicFrame><p:xfrm><a:off x="0" y="0"/><a:ext cx="4000" cy="800"/></p:xfrm><a:graphic><a:graphicData><a:tbl><a:tblGrid><a:gridCol w="2000"/><a:gridCol w="2000"/></a:tblGrid><a:tr h="200">{}{}</a:tr><a:tr h="200">{}{}</a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame></p:spTree></p:cSld></p:sld>"#,
        cell(r#" gridSpan="2""#, "đầu"),
        cell(r#" hMerge="1""#, ""),
        cell("", "a"),
        cell("", "b"),
    );
    let rel = |kind: &str, target: &str| {
        format!(r#"<Relationships><Relationship Id="rId1" Type="x/{kind}" Target="{target}"/></Relationships>"#)
    };
    let mut zw = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
    for (name, body) in [
        ("ppt/presentation.xml", r#"<p:presentation><p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst><p:sldSz cx="4000" cy="2000"/></p:presentation>"#.to_string()),
        ("ppt/_rels/presentation.xml.rels", rel("slide", "slides/slide1.xml")),
        ("ppt/slides/slide1.xml", slide),
        ("ppt/slides/_rels/slide1.xml.rels", rel("slideLayout", "../slideLayouts/l.xml")),
        ("ppt/slideLayouts/l.xml", "<p:sldLayout/>".to_string()),
        ("ppt/slideLayouts/_rels/l.xml.rels", rel("slideMaster", "../slideMasters/m.xml")),
        ("ppt/slideMasters/m.xml", r#"<p:sldMaster><p:clrMap tx1="dk1"/></p:sldMaster>"#.to_string()),
        ("ppt/slideMasters/_rels/m.xml.rels", rel("theme", "../theme/t.xml")),
        ("ppt/theme/t.xml", r#"<a:theme><a:themeElements><a:clrScheme><a:dk1><a:srgbClr val="000000"/></a:dk1></a:clrScheme></a:themeElements></a:theme>"#.to_string()),
    ] {
        zw.start_file(name, zip::write::FileOptions::default()).unwrap();
        zw.write_all(body.as_bytes()).unwrap();
    }
    zw.finish().unwrap();
    let (ok, out) = run(&["render", &file, "41"]);
    assert!(ok, "{out}");
    let lines: Vec<&str> = out.split('\n').skip(1).take(5).collect();
    assert_eq!(lines[0].chars().count(), 41, "{out}");
    assert!(lines[0].starts_with('┌') && lines[0].ends_with('┐') && !lines[0].contains('┬'), "{out}");
    assert!(lines[1].starts_with("│đầu") && lines[1].ends_with('│') && lines[1].matches('│').count() == 2, "{out}");
    assert!(lines[2].starts_with('├') && lines[2].contains('┬') && lines[2].ends_with('┤'), "{out}");
    assert!(lines[3].matches('│').count() == 3 && lines[4].starts_with('└') && lines[4].contains('┴'), "{out}");

    // cells stay editable between the borders; the borders are read-only
    let drawn = out.split_once("\n@@STYLE@@\n").unwrap().0.to_string() + "\n";
    let (canvas, copy) = (format!("{file}.txt"), format!("{file}.copy"));
    let save = |text: String| {
        std::fs::write(&canvas, text).unwrap();
        run(&["savecanvas", &file, "41", &canvas, &copy])
    };
    let (ok, msg) = save(drawn.replacen("│a ", "│xa", 1));
    assert!(ok, "{msg}");
    assert!(entry(&copy, "ppt/slides/slide1.xml").contains(">xa<"));
    let (ok, msg) = save(drawn.replacen("├─", "├x", 1));
    assert!(!ok && msg.starts_with("NOT saved"), "{msg}");
}
