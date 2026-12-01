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
