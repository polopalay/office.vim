" Commands shared by several file types, and the automatic backend build.
if exists('g:loaded_officePlugin')
    finish
endif
let g:loaded_officePlugin = 1

" Build after a fresh install or an update, without blocking startup.
augroup OfficeBuild
    autocmd!
    autocmd VimEnter * call office#AutoBuild()
    if exists('##PackChanged')
        autocmd PackChanged * call timer_start(100, {-> office#AutoBuild()})
    endif
augroup END
if v:vim_did_enter
    call office#AutoBuild()
endif

" Call Docx<name>() or Excel<name>() according to the buffer's file type.
function! s:Dispatch(name, ...) abort
    let l:prefix = get({'docx': 'Docx', 'excel': 'Excel'}, &filetype, '')
    if empty(l:prefix)
        echoerr ':Office' . a:name . ' works only in .docx and .xlsx buffers'
        return
    endif
    call call(l:prefix . a:name, a:000)
endfunction

function! s:Save() abort
    if &filetype =~# '^pptx'
        write
    else
        call s:Dispatch('Save')
    endif
endfunction

function! OfficeGotoComplete(A, L, P) abort
    let l:prefix = get({'docx': 'Docx', 'excel': 'Excel'}, &filetype, '')
    return empty(l:prefix) ? [] : call(l:prefix . 'GotoComplete', [a:A, a:L, a:P])
endfunction

command! OfficeBuild if office#Build() | echo 'Build success: ' . office#Bin() | endif
command! OfficeSave call <SID>Save()
command! -range OfficeBold call <SID>Dispatch('Bold', <line1>, <line2>)
command! -range OfficeItalic call <SID>Dispatch('Italic', <line1>, <line2>)
command! -nargs=1 -complete=customlist,OfficeGotoComplete OfficeGoto call <SID>Dispatch('Goto', <q-args>)
