" View and edit the text of PowerPoint .pptx files (one paragraph per line).
if exists('g:loaded_pptxPlugin')
    finish
endif
let g:loaded_pptxPlugin = 1

let s:rs_root = fnamemodify(expand('<sfile>:p'), ':h:h') . '/rs'
let s:bin = s:rs_root . '/target/release/pptx' . (has('win32') ? '.exe' : '')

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

function! s:Build() abort
    if !executable('cargo')
        echoerr 'cargo not found in PATH'
        return 0
    endif
    echo 'Building pptx...'
    let l:out = systemlist('cargo build --release -p pptx --manifest-path '
                \ . shellescape(s:rs_root . '/Cargo.toml'))
    if v:shell_error
        echoerr join(l:out, "\n")
        return 0
    endif
    return 1
endfunction
command! PptxBuild if s:Build() | echo 'Build success' | endif

" Rebuild when the sources are newer than the binary (after a plugin update).
function! s:EnsureBuilt() abort
    let l:src = glob(s:rs_root . '/pptx/src/*.rs', 0, 1)
                \ + [s:rs_root . '/Cargo.toml', s:rs_root . '/pptx/Cargo.toml']
    if filereadable(s:bin) && getftime(s:bin) >= max(map(l:src, 'getftime(v:val)'))
        return 1
    endif
    return s:Build() || filereadable(s:bin)
endfunction

function! s:Run(args) abort
    return systemlist(join(map([s:bin] + a:args, 'shellescape(v:val)'), ' '))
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
    if !s:EnsureBuilt()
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
