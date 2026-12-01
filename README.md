# office.vim

View and edit `.docx`, `.xlsx` and `.pptx` files as text inside Vim 8.2+ / Neovim 0.7+. Rust backend, no Office installation needed.

## Install

```vim
Plug 'polopalay/office.vim'
```

Remove `docx.vim` and `excel.vim` first: they share load guards with this plugin, so whichever loads first wins.

Needs `cargo`. All file types share one backend (`rs/target/release/office`). It is built in the background at startup when missing or older than its sources (so after installing or updating the plugin), and before opening a file if still needed. `:OfficeBuild` builds by hand.

## Commands

Every command starts with `Office`. `:OfficeSave`, `:OfficeBold`, `:OfficeItalic` and `:OfficeGoto` act according to the buffer's file type. The former `:Docx*` and `:Excel*` names no longer exist.

## Word and Excel

Commands, key bindings and limitations: [docs/docx.md](docs/docx.md), [docs/excel.md](docs/excel.md).

## PowerPoint

Each slide starts with a `═══ Slide N ═══` line, followed by one line per paragraph (shapes and table cells, in file order), then speaker notes under `─── Notes ───`. Edit the text and `:w`. Only the changed text is rewritten; everything else in the file is kept.

### Slide view

`:OfficePreview` draws the slides in a new tab (`:vertical OfficePreview` or `:botright OfficePreview` for a split): text blocks, tables, fill and text colors, bold, italic and underline at their positions, scaled to the window width. Type directly on the text and `:w` saves it, then the slides are drawn again.

* Neighbouring text on a row shifts while you type; the layout is redrawn on save
* Typing at either edge of a text belongs to that text
* A save is refused, and the file left untouched, for: rows added or removed, text typed in empty space, changes to bullets, numbers, table borders or layout/master text, one change spanning two blocks, and anything the text view refuses (line breaks, fields)
* Only one changed span per row: to edit two blocks on the same row, save in between
* Edits on two rows of one paragraph merge into one change and lose the formatting between them: save in between
* `:w other.pptx` is refused on the slide view
* Paragraphs that are not completely on screen are read-only; use the text view
* Images (including background pictures), charts, SmartArt, rotation, font sizes and table styles are not drawn, so the background is darkened where light text would otherwise be unreadable; text that does not fit its box runs on below it
* `:e!` discards the edits made on the slide view
* Edit in one buffer at a time: after a save in one, an unmodified other buffer reloads; a modified one refuses to save

### Text view

Limitations:

* Text only: no layout, images, charts, SmartArt or animations
* Lines cannot be added or removed, so no new/deleted paragraphs or slides; marker lines must not change
* Empty paragraphs are not shown
* Lines are matched by position: moving lines moves only the text, bullets and formatting stay in place; save between moves
* A soft line break shows as U+2028 and cannot be added or removed; date and slide-number fields are read-only
* Changed text takes the formatting of the run where the change starts; two separate edits on one line count as one change spanning both (save between them to keep formatting)
* Creating a new `.pptx` is not supported
* If the file changed on disk, saving is refused (`:e!` reloads, `:w!` overwrites)

## Development

```sh
cd rs && cargo test --release
```

## License

MIT
