" Shared Rust backend: location and (automatic) build.
let s:rs = fnamemodify(expand('<sfile>:p'), ':h:h') . '/rs'
let s:bin = s:rs . '/target/release/office' . (has('win32') ? '.exe' : '')
" Written after each successful build. Cargo does not always relink, so the
" binary's own mtime cannot tell whether it is up to date.
let s:stamp = s:rs . '/target/release/.office-stamp'
let s:building = 0

function! office#Bin() abort
    return s:bin
endfunction

function! s:Fresh() abort
    let l:src = glob(s:rs . '/src/**/*.rs', 0, 1) + [s:rs . '/Cargo.toml']
    return filereadable(s:bin) && getftime(s:stamp) >= max(map(l:src, 'getftime(v:val)'))
endfunction

function! s:Cargo() abort
    " ~/.cargo/bin: editors started outside a login shell may lack it in PATH.
    for l:cargo in ['cargo', expand('~/.cargo/bin/cargo')]
        if executable(l:cargo)
            return l:cargo
        endif
    endfor
    return ''
endfunction

function! s:Command() abort
    return [s:Cargo(), 'build', '--release', '--manifest-path', s:rs . '/Cargo.toml']
endfunction

" Synchronous build. Returns 1 on success.
function! office#Build() abort
    if empty(s:Cargo())
        echoerr 'cargo not found (install Rust: https://rustup.rs)'
        return 0
    endif
    echo 'Building office...'
    let l:out = systemlist(join(map(s:Command(), 'shellescape(v:val)'), ' '))
    if v:shell_error
        echoerr join(l:out, "\n")
        return 0
    endif
    call writefile([], s:stamp)
    return 1
endfunction

" Used before opening a file; an outdated binary is still used if a build fails.
function! office#EnsureBuilt() abort
    return s:Fresh() || office#Build() || filereadable(s:bin)
endfunction

function! s:Done(code) abort
    let s:building = 0
    if a:code == 0
        call writefile([], s:stamp)
        echomsg 'office.vim: build finished'
    else
        echohl WarningMsg
        echomsg 'office.vim: build failed, run :OfficeBuild to see why'
        echohl None
    endif
endfunction

" Background build when the binary is missing or older than the sources.
function! office#AutoBuild() abort
    if !isdirectory(s:rs)
        return
    endif
    if s:building || s:Fresh() || empty(s:Cargo())
        return
    endif
    let s:building = 1
    echomsg 'office.vim: building in the background...'
    if has('nvim')
        call jobstart(s:Command(), {'on_exit': {id, code, event -> s:Done(code)}})
    elseif has('job')
        call job_start(s:Command(), {'in_io': 'null', 'out_io': 'null', 'err_io': 'null',
                    \ 'exit_cb': {job, code -> s:Done(code)}})
    else
        let s:building = 0
    endif
endfunction
