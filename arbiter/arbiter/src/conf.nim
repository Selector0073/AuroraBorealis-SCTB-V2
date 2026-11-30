import std/strformat
import std/os
import std/strutils

let HOME = getEnv("HOME")
const APP_NAME {.strdefine.} = "varden"


## Appends a new ``key=value`` directive to the config file.
##
## Arguments:
##   - ``param``: directive key.
##   - ``value``: directive value.
proc add_conf*(param, value: string) =
    let f = open(fmt"{HOME}/.config/{APP_NAME}/config.toml", fmAppend)
    defer: f.close()
    f.writeLine(fmt"{param}={value}")



## Reads directives from the config file.
##
## Arguments:
##   - ``param``: ``"all"`` to read the whole file, or a directive key.
##
## Returns the requested content, or an empty string when not found.
proc read_conf*(param = "all"): string =
    if param == "all":
        return readFile(fmt"{HOME}/.config/{APP_NAME}/config.toml")
    else:
        for line in lines(fmt"{HOME}/.config/{APP_NAME}/config.toml"):
            if line.contains(param):
                return line.split('=', maxsplit = 1)[1]
        return ""



## Replaces the value of an existing directive in the config file.
##
## Arguments:
##   - ``param``:     directive key to match.
##   - ``new_value``: new value for the matched directive(s).
proc update_conf*(param, new_value: string) =
    let filePath = fmt"{HOME}/.config/{APP_NAME}/config.toml"
    var linesSeq = readFile(filePath).splitLines()

    for i in 0 ..< linesSeq.len:
        if linesSeq[i].startsWith(fmt"{param}="):
            if new_value == "":
                linesSeq[i] = ""
            else:
                linesSeq[i] = fmt"{param}={new_value}"

    writeFile(filePath, linesSeq.join("\n") & "\n")
