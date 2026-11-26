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



## Checks whether a string is safe to use as a service/process name.
##
## A name is considered unsafe when it is empty, contains a control
## character, a non-ASCII character, any char in ``FORBIDDEN_CHARS``, or is
## the special ``.`` / ``..`` entry.
##
## Arguments:
##   - ``name``: string to validate.
##
## Returns ``true`` when the name is forbidden (unsafe), ``false`` otherwise.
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



## Returns the list of watched process names from the config.
##
## Reads the ``processes`` directive and splits it on commas. Empty elements
## are retained in the order they appear.
##
## Returns a sequence of process names.
proc get_processes*(): seq[string] =
    let data = read_conf("processes")
    let processes: seq[string] = data.split(',')
    return processes



## Appends a process name to the ``processes`` directive.
##
## Arguments:
##   - ``name``: process name to add to the watch list.
proc add_process*(name: string) =
    let old_conf = read_conf("processes")
    update_conf("processes", fmt"{old_conf}{name},")



## Removes a process name from the ``processes`` directive.
##
## Arguments:
##   - ``name``: process name to remove from the watch list.
proc remove_process*(name: string) =
    let old_conf = read_conf("processes")
    let names = old_conf.split(',').filterIt(it.len > 0 and it != name)
    let new_conf = names.mapIt(it & ",").join("")
    update_conf("processes", new_conf)