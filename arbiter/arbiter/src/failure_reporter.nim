import std/os
import std/strutils
import std/strformat

import mailer
import systemd
import common


proc main() =
    if paramCount() < 1:
        stderr.writeLine("Error: failed unit name is required as argument 1")
        quit(1)

    let failedUnit = paramStr(1).strip()
    if failedUnit.len == 0:
        stderr.writeLine("Error: failed unit name is empty")
        quit(1)
    if has_forbidden_chars(failedUnit):
        stderr.writeLine("Error: failed unit name contains forbidden characters")
        quit(1)

    let logs = view_logs_systemd(failedUnit, 15)

    send_msg("error", fmt"User service {failedUnit} has crashed", failedUnit, logs)



when isMainModule:
    main()