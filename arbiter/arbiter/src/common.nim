import std/strutils
import std/strformat
import std/sequtils

import conf


const FORBIDDEN_CHARS: set[char] = {
        '|', ',', ';', '/', '\\', ':', '[', ']', '{', '}',
        '(', ')', '<', '>', '"', '\'', '`', '~', '!', '?',
        '*', '$', '%', '^', '&', '+', '=', '#', ' ',
        '\t', '\n', '\r', '\v', '\f'
    }



func has_forbidden_chars*(name: string): bool =
    if name.len == 0:
        return true

    for ch in name:
        let code = ord(ch)
        if code <= 0x1F or code == 0x7F:
            return true
        if ch in FORBIDDEN_CHARS:
            return true
        if code >= 0x80:
            return true

    if name == "." or name == "..":
        return true

    return false



proc get_processes*(): seq[string] =
    let data = read_conf("processes")
    let processes: seq[string] = data.split(',')
    return processes



proc add_process*(name: string) =
    let old_conf = read_conf("processes")
    update_conf("processes", fmt"{old_conf}{name},")



proc remove_process*(name: string) =
    let old_conf = read_conf("processes")
    let names = old_conf.split(',').filterIt(it.len > 0 and it != name)
    let new_conf = names.mapIt(it & ",").join("")
    update_conf("processes", new_conf)