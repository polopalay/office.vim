" View and edit the text of PowerPoint .pptx files (one paragraph per line).
if exists('g:loaded_pptxPlugin')
    finish
endif
let g:loaded_pptxPlugin = 1

augroup PptxViewer
    autocmd!
    autocmd BufReadCmd *.pptx call s:Open()
    " Without this, :w on a new file would write plain text into a .pptx.
    autocmd BufNewFile *.pptx call s:NewFile()
augroup END

function! s:NewFile() abort
    setlocal buftype=nofile noswapfile nomodifiable
    echoerr 'Creating .pptx is not supported'
endfunction

" pptx is a zip: keep Vim's zip.vim away from it.
function! s:OverrideZip() abort
    for l:event in ['BufReadCmd', 'BufWriteCmd']
        if exists('#zip#' . l:event . '#*.pptx')
            execute 'autocmd! zip ' . l:event . ' *.pptx'
        endif
    endfor
endfunction
augroup PptxViewerInit
    autocmd!
    autocmd VimEnter,SourcePost * call s:OverrideZip()
augroup END

function! s:Run(args) abort
    return systemlist(join(map([office#Bin(), 'pptx'] + a:args, 'shellescape(v:val)'), ' '))
endfunction

" ponytail: mtime (seconds) + size; hash the file if that proves too coarse.
function! s:Stamp(file) abort
    return [getftime(a:file), getfsize(a:file)]
endfunction

function! s:SetLines(lines) abort
    if getline(1, '$') !=# a:lines
        silent! call deletebufline('%', len(a:lines) + 1, '$')
        call setline(1, a:lines)
    endif
endfunction

function! s:Open() abort
    " Locked until loaded, so a failed open can never be written over the file.
    " nomodeline: the text comes from an untrusted document.
    setlocal buftype=nofile noswapfile nomodifiable nomodeline
    autocmd! PptxViewer BufWriteCmd <buffer>
    let b:pptx_file = fnamemodify(expand('<amatch>'), ':p')
    if !office#EnsureBuilt()
        return
    endif
    let l:out = s:Run(['open', b:pptx_file])
    if v:shell_error
        echoerr join(l:out, "\n")
        return
    endif
    let b:pptx_stamp = s:Stamp(b:pptx_file)
    setlocal modifiable noreadonly
    " No undo step for loading, so `u` cannot empty the buffer.
    let l:undolevels = &l:undolevels
    setlocal undolevels=-1
    call s:SetLines(l:out)
    let &l:undolevels = l:undolevels
    setlocal buftype=acwrite bufhidden=hide wrap linebreak filetype=pptx nomodified
    syntax match PptxSlide /^═══ Slide \d\+ ═══$/
    syntax match PptxNotes /^─── Notes ───$/
    highlight default link PptxSlide Title
    highlight default link PptxNotes Comment
    autocmd PptxViewer BufWriteCmd <buffer> call s:Save(expand('<amatch>'))
endfunction

function! s:Save(path) abort
    let l:target = fnamemodify(a:path, ':p')
    let l:other = resolve(l:target) !=# resolve(b:pptx_file)
    if l:other && filereadable(l:target) && !v:cmdbang
        echoerr 'File exists (add ! to override): ' . l:target
        return
    endif
    if !l:other && !v:cmdbang && s:Stamp(b:pptx_file) != b:pptx_stamp
        echoerr 'NOT saved: file changed on disk (:e! to reload, :w! to overwrite)'
        return
    endif
    let l:tmp = tempname()
    call writefile(getline(1, '$'), l:tmp)
    let l:out = s:Run(['save', b:pptx_file, l:tmp, l:target])
    let l:failed = v:shell_error
    call delete(l:tmp)
    if l:failed
        echoerr join(l:out, "\n")
        return
    endif
    if l:other
        echo 'Written: ' . l:target
        return
    endif
    let b:pptx_stamp = s:Stamp(b:pptx_file)
    call s:SetLines(l:out)
    set nomodified
    echo 'PPTX saved'
endfunction

" ---- slide view: the slides drawn in place, text editable ----
let s:ns = has('nvim') ? nvim_create_namespace('office_preview') : 0
let s:groups = {}

function! s:Cterm(hex) abort
    let [l:r, l:g, l:b] = map([a:hex[0:1], a:hex[2:3], a:hex[4:5]], {_, v -> (str2nr(v, 16) * 5 + 127) / 255})
    return 16 + 36 * l:r + 6 * l:g + l:b
endfunction

function! s:Group(b, i, u, fg, bg) abort
    let l:name = 'OfficeView_' . a:b . a:i . a:u . '_' . a:fg . '_' . a:bg
    if !has_key(s:groups, l:name)
        let l:attr = join(filter([a:b ? 'bold' : '', a:i ? 'italic' : '', a:u ? 'underline' : ''], '!empty(v:val)'), ',')
        let l:attr = empty(l:attr) ? 'NONE' : l:attr
        let s:groups[l:name] = printf('highlight %s gui=%s cterm=%s guifg=#%s guibg=#%s ctermfg=%d ctermbg=%d',
                    \ l:name, l:attr, l:attr, a:fg, a:bg, s:Cterm(a:fg), s:Cterm(a:bg))
        execute s:groups[l:name]
        if !has('nvim')
            " typing at the end of a block keeps its look
            call prop_type_add(l:name, {'highlight': l:name, 'end_incl': v:true})
        endif
    endif
    return l:name
endfunction

" A color scheme change clears highlight groups.
function! s:Redefine() abort
    for l:command in values(s:groups)
        execute l:command
    endfor
endfunction
autocmd PptxViewer ColorScheme * call s:Redefine()

" Show the output of `render` / `savecanvas`. Returns 0 if it has no style block.
function! s:Draw(out) abort
    let l:split = index(a:out, '@@STYLE@@')
    if l:split < 0
        return 0
    endif
    let l:view = winsaveview()
    let b:pptx_stamp = s:Stamp(b:pptx_source)
    setlocal modifiable
    " no undo across a redraw: it would bring back a stale drawing
    let l:undolevels = &l:undolevels
    setlocal undolevels=-1
    call s:SetLines(a:out[: l:split - 1])
    let &l:undolevels = l:undolevels
    if has('nvim')
        call nvim_buf_clear_namespace(0, s:ns, 0, -1)
    else
        call prop_clear(1, line('$'))
    endif
    for l:item in a:out[l:split + 1 :]
        let [l:line, l:start, l:len, l:b, l:i, l:u, l:fg, l:bg] = split(l:item, ' ')
        let l:group = s:Group(str2nr(l:b), str2nr(l:i), str2nr(l:u), l:fg, l:bg)
        if has('nvim')
            call nvim_buf_set_extmark(0, s:ns, l:line - 1, str2nr(l:start),
                        \ {'end_col': l:start + l:len, 'hl_group': l:group, 'end_right_gravity': v:true})
        else
            call prop_add(str2nr(l:line), l:start + 1, {'length': str2nr(l:len), 'type': l:group})
        endif
    endfor
    setlocal nomodified
    call winrestview(l:view)
    return 1
endfunction

function! s:Render() abort
    if !office#EnsureBuilt()
        return
    endif
    let b:pptx_cols = winwidth(0)
    let l:out = s:Run(['render', b:pptx_source, string(b:pptx_cols)])
    if v:shell_error || !s:Draw(l:out)
        echoerr join(l:out, "\n")
        return
    endif
    " editable only once loaded, so a failed load can never be saved
    setlocal buftype=acwrite
endfunction

function! s:SaveView(target) abort
    if a:target !=# bufname('%')
        echoerr 'NOT saved: the slide view only saves its own file; use the text view to write another one'
        return
    endif
    if !v:cmdbang && s:Stamp(b:pptx_source) != b:pptx_stamp
        echoerr 'NOT saved: file changed on disk (:w! to overwrite, :e! to discard this view''s edits)'
        return
    endif
    let l:tmp = tempname()
    call writefile(getline(1, '$'), l:tmp)
    let l:out = s:Run(['savecanvas', b:pptx_source, string(b:pptx_cols), l:tmp])
    let l:failed = v:shell_error
    call delete(l:tmp)
    if l:failed || !s:Draw(l:out)
        echoerr join(l:out, "\n")
        return
    endif
    echo 'PPTX saved'
endfunction

" On entering a buffer: redraw / reload it if the other one saved the file.
function! s:Refresh() abort
    if exists('b:pptx_source') && exists('b:pptx_stamp') && s:Stamp(b:pptx_source) != b:pptx_stamp
        if &modified
            echomsg 'The file changed on disk; this view still holds unsaved edits'
        else
            call s:Render()
        endif
    elseif exists('b:pptx_file') && exists('b:pptx_stamp') && !&modified
                \ && s:Stamp(b:pptx_file) != b:pptx_stamp
        let l:out = s:Run(['open', b:pptx_file])
        if !v:shell_error
            let b:pptx_stamp = s:Stamp(b:pptx_file)
            call s:SetLines(l:out)
            setlocal nomodified
        endif
    endif
endfunction
autocmd PptxViewer BufEnter * call s:Refresh()
" :e! on the view drops its edits and draws the file again.
autocmd PptxViewer BufReadCmd pptxview://* if exists('b:pptx_source') | call s:Render() | endif

" :OfficePreview opens in a new tab; :vertical / :botright OfficePreview split.
function! s:Preview(mods) abort
    if &filetype !=# 'pptx' || !exists('b:pptx_file')
        echoerr ':OfficePreview works only in .pptx buffers'
        return
    endif
    if &modified
        echomsg 'The slide view shows the saved file; :w first to include your changes'
    endif
    let l:file = b:pptx_file
    let l:slide = matchstr(getline(search('^═══ Slide \d\+ ═══$', 'bcnW')), '\d\+')
    " must not end in .pptx, or the text view's autocommands would take it
    let l:name = 'pptxview://' . l:file . '::slides'
    let l:buf = bufnr('^' . l:name . '$')
    let l:win = l:buf > 0 ? bufwinid(l:buf) : -1
    if l:win > 0
        call win_gotoid(l:win)
    else
        execute (empty(a:mods) ? 'tab' : a:mods) 'split'
        " an existing buffer may hold unsaved edits: show it as it is
        execute 'silent' (l:buf > 0 ? 'buffer ' . l:buf : 'edit ' . fnameescape(l:name))
        setlocal nowrap nonumber norelativenumber signcolumn=no nolist nocursorline
    endif
    if !exists('b:pptx_source')
        " locked until the first render succeeds
        setlocal buftype=nofile bufhidden=hide noswapfile nobuflisted nomodeline nomodifiable
        setlocal textwidth=0 wrapmargin=0 formatoptions= noautoindent nosmartindent indentexpr=
        setlocal filetype=pptxview
        let b:pptx_source = l:file
        inoremap <buffer> <CR> <Cmd>echo 'Rows cannot be added on the slide view'<CR>
        autocmd PptxViewer BufWriteCmd <buffer> call s:SaveView(expand('<amatch>'))
        call s:Render()
    elseif !&modified
        call s:Render()
    endif
    if !empty(l:slide) && !&modified && search('^═══ Slide ' . l:slide . ' ═══$', 'w')
        normal! zt
    endif
endfunction
command! OfficePreview call s:Preview(<q-mods>)
