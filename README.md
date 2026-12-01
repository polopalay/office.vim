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

A `.pptx` opens with its slides drawn as text: text blocks, tables, cell and box fill colors, accent text colors, bold, italic and underline at their positions on the editor's own background, scaled to the window width (redrawn when it changes, unless there are unsaved edits). Type directly on the text and `:w`. Only the changed text is rewritten; everything else in the file is kept.

Editing:

* Neighbouring text on a row shifts while you type; the layout is redrawn on save
* Typing at either edge of a text belongs to that text
* A save is refused, and the file left untouched, for: rows added or removed, text typed in empty space, changes to bullets, numbers, table borders or layout/master text, one change spanning two blocks, and changes to soft line breaks or date / slide-number fields
* Only one changed span per row: to edit two blocks on the same row, save in between
* Changed text takes the formatting of the run where the change starts; edits on two rows of one paragraph merge into one change and lose the formatting between them: save in between
* If the file changed on disk, saving is refused (`:e!` reloads, `:w!` overwrites)

Not supported:

* Speaker notes are not shown
* Paragraphs that are not completely on screen are read-only
* No new or deleted paragraphs or slides; creating a new `.pptx`
* Images (including background pictures), charts, SmartArt, rotation, font sizes and table styles and slide backgrounds are not drawn (near-black, near-white and very pale text uses the editor's color); text that does not fit its box runs on below it

## Development

```sh
cd rs && cargo test --release
```

## License

MIT
