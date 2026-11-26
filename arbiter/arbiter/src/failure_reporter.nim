import std/os
import std/strutils
import std/strformat

import mailer
import systemd


## Entry point of the failure reporter.
##
## Reads the failed unit name from the first CLI argument, fetches its last
## 15 log lines and sends an ``error`` notification describing the crash.
##
## Exits with code ``1`` when the unit name argument is missing or empty.
proc main() =
    if paramCount() < 1:
        stderr.writeLine("Error: failed unit name is required as argument 1")
        quit(1)

    let failedUnit = paramStr(1).strip()
    if failedUnit.len == 0:
        stderr.writeLine("Error: failed unit name is empty")
        quit(1)

    let logs = view_logs_systemd(failedUnit, 15)

    send_msg("error", fmt"User service {failedUnit} has crashed", failedUnit, logs)



when isMainModule:
    main()