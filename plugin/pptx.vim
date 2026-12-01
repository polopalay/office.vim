" View and edit PowerPoint .pptx files: the slides are drawn in place and
" their text can be typed over.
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

let s:ns = has('nvim') ? nvim_create_namespace('office_slides') : 0
let s:groups = {}

function! s:Cterm(hex) abort
    let [l:r, l:g, l:b] = map([a:hex[0:1], a:hex[2:3], a:hex[4:5]], {_, v -> (str2nr(v, 16) * 5 + 127) / 255})
    return 16 + 36 * l:r + 6 * l:g + l:b
endfunction

function! s:Group(b, i, u, fg, bg) abort
    " a color `-` leaves the editor's own
    let l:name = 'OfficeView_' . a:b . a:i . a:u . '_' . tr(a:fg, '-', 'N') . '_' . tr(a:bg, '-', 'N')
    if !has_key(s:groups, l:name)
        let l:attr = join(filter([a:b ? 'bold' : '', a:i ? 'italic' : '', a:u ? 'underline' : ''], '!empty(v:val)'), ',')
        let l:attr = empty(l:attr) ? 'NONE' : l:attr
        let s:groups[l:name] = printf('highlight %s gui=%s cterm=%s', l:name, l:attr, l:attr)
        for [l:key, l:hex] in [['fg', a:fg], ['bg', a:bg]]
            if l:hex !=# '-'
                let s:groups[l:name] .= printf(' gui%s=#%s cterm%s=%d', l:key, l:hex, l:key, s:Cterm(l:hex))
            endif
        endfor
        execute s:groups[l:name]
        if !has('nvim')
            " typing at the end of a block keeps its look
            call prop_type_add(l:name, {'highlight': l:name, 'end_incl': v:true})
        endif
    endif
    return l:name
endfunction


function! s:ClearColors() abort
    if has('nvim')
        call nvim_buf_clear_namespace(0, s:ns, 0, -1)
    else
        call prop_clear(1, line('$'))
    endif
    syntax clear
endfunction

" `styles`: lines of `line byte_start byte_len b i u fg bg`
function! s:Color(styles) abort
    for l:item in a:styles
        let [l:line, l:start, l:len, l:b, l:i, l:u, l:fg, l:bg] = split(l:item, ' ')
        let l:group = s:Group(str2nr(l:b), str2nr(l:i), str2nr(l:u), l:fg, l:bg)
        if has('nvim')
            call nvim_buf_set_extmark(0, s:ns, l:line - 1, str2nr(l:start),
                        \ {'end_col': l:start + l:len, 'hl_group': l:group, 'end_right_gravity': v:true})
        else
            call prop_add(str2nr(l:line), l:start + 1, {'length': str2nr(l:len), 'type': l:group})
        endif
    endfor
endfunction

" Show the output of `render` / `savecanvas`, drawn `cols` wide.
" Returns 0, leaving the buffer alone, if it has no style block.
function! s:Show(out, cols) abort
    let l:split = index(a:out, '@@STYLE@@')
    if l:split < 0
        return 0
    endif
    let l:view = winsaveview()
    let b:pptx_cols = a:cols
    let b:pptx_stamp = s:Stamp(b:pptx_file)
    setlocal modifiable noreadonly
    call s:ClearColors()
    " no undo across a load: `u` must not bring back an empty or stale buffer
    let l:undolevels = &l:undolevels
    setlocal undolevels=-1
    call s:SetLines(a:out[: l:split - 1])
    let &l:undolevels = l:undolevels
    call s:Color(a:out[l:split + 1 :])
    setlocal buftype=acwrite bufhidden=hide nomodified
    call winrestview(l:view)
    return 1
endfunction

" Draw the file into the current buffer. Returns 1 on success.
function! s:Load() abort
    " set first: they decide the width available to the drawing
    setlocal nowrap nonumber norelativenumber signcolumn=no foldcolumn=0 nolist nocursorline
    let l:cols = winwidth(0)
    let l:out = s:Run(['render', b:pptx_file, string(l:cols)])
    if !v:shell_error && s:Show(l:out, l:cols)
        return 1
    endif
    echohl ErrorMsg | echomsg join(l:out, ' ') | echohl None
    return 0
endfunction

function! s:Open() abort
    " Locked until loaded, so a failed open can never be written over the file.
    " nomodeline: the text comes from an untrusted document.
    setlocal buftype=nofile noswapfile nomodifiable nomodeline
    setlocal textwidth=0 wrapmargin=0 formatoptions= noautoindent nosmartindent indentexpr=
    autocmd! PptxViewer BufWriteCmd <buffer>
    let b:pptx_file = fnamemodify(expand('<amatch>'), ':p')
    if !office#EnsureBuilt()
        return
    endif
    setlocal filetype=pptx
    inoremap <buffer> <CR> <Cmd>echo 'Rows cannot be added to a slide'<CR>
    if s:Load()
        autocmd PptxViewer BufWriteCmd <buffer> call s:Save(expand('<amatch>'))
    endif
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
    let l:out = s:Run(['savecanvas', b:pptx_file, string(b:pptx_cols), l:tmp, l:target])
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
    if s:Show(l:out, b:pptx_cols)
        " the window may have been resized while there were unsaved edits
        call s:Refresh()
        echo 'PPTX saved'
    endif
endfunction

" Redraw an unmodified buffer when the window width or the file changed.
function! s:Refresh() abort
    if !exists('b:pptx_stamp') || &modified
        return
    endif
    if winwidth(0) != b:pptx_cols || s:Stamp(b:pptx_file) != b:pptx_stamp
        if filereadable(b:pptx_file)
            call s:Load()
        endif
    endif
endfunction
" A window can be resized while another one is current (file tree, :vsplit).
function! s:RefreshWindows() abort
    for l:window in range(1, winnr('$'))
        if !empty(getbufvar(winbufnr(l:window), 'pptx_file'))
            call win_execute(win_getid(l:window), 'call s:Refresh()')
        endif
    endfor
endfunction
augroup PptxRefresh
    autocmd!
    autocmd BufEnter * call s:Refresh()
    autocmd VimEnter,VimResized * call s:RefreshWindows()
    if exists('##WinResized')
        autocmd WinResized * call s:RefreshWindows()
    endif
    " a color scheme change clears highlight groups
    autocmd ColorScheme * for s:command in values(s:groups) | execute s:command | endfor
augroup END
