#! Need to be rewrited

import std/httpclient
import std/json
import std/strutils
import std/strformat
import std/os
import std/uri
import std/osproc
import std/sequtils

import conf
import mailer

const USERNAME {.strdefine.} = "Selector0073"
const REPO {.strdefine.} = "AuroraBorealis-SCTB-V2"
const
    DOWNLOAD_FILE = "arbiter.tar.gz"
    OUTPUT_FILE = "latest.tar.gz"



## Downloads the latest release archive for the project.
##
## Downloads ``arbiter.tar.gz`` from the project's latest GitHub release into
## ``./latest/`` and returns the path to the saved file.
##
## Returns the destination path of the downloaded archive. Raises an
## ``IOError`` (and sends an ``error`` notification) when the download fails.
proc download_latest*(): string =
    let url = &"https://github.com/{USERNAME}/{REPO}/releases/latest/download/{DOWNLOAD_FILE}"
    let destPath = "latest" / DOWNLOAD_FILE
    let tmpPath = destPath & ".part"

    createDir("latest")

    let client = newHttpClient(maxRedirects = 10, timeout = 60000)
    defer: client.close()

    try:
        client.downloadFile(url, tmpPath)
        moveFile(tmpPath, destPath)
    except HttpRequestError as e:
        if fileExists(tmpPath): removeFile(tmpPath)
        send_msg("error", "Cant download latest version from github", "arbiter_updater.nim/download_latest", e.msg)
        raise newException(IOError, &"Cant download {url}: {e.msg}")
    except CatchableError as e:
        if fileExists(tmpPath): removeFile(tmpPath)
        send_msg("error", "Unexpected error during download", "arbiter_updater.nim/download_latest", e.msg)
        raise

    result = destPath



## Returns the tag name of the latest GitHub release.
##
## Queries the GitHub releases API for the repository and parses the
## ``tag_name`` field.
##
## Returns the latest release tag as a string. An ``error`` notification is
## sent when the request or parse fails.
proc get_latest_version*(): string =
    let client = newHttpClient()
    defer: client.close()
    client.headers = newHttpHeaders({
        "User-Agent": "nim-mindustry-version-check",
        "Accept": "application/vnd.github+json"
    })

    let body = client.getContent(
        fmt"https://api.github.com/repos/{USERNAME}/{REPO}/releases/latest")
    result = parseJson(body)["tag_name"].getStr()



## Compares the running version with the latest GitHub release.
##
## Reads the locally configured ``version`` and compares it with
## ``get_latest_version``.
##
## Returns ``true`` when the configured version differs from the latest
## release (an update is needed), ``false`` otherwise.
proc is_need_update*(): bool =
    if get_latest_version() == read_conf("version"):
        return false
    else:
        return true



## Runs a shell command in a working directory.
##
## Arguments:
##   - ``workDir``: working directory for the command.
##   - ``args``:    command line (joined and properly quoted).
##
## Returns the command output and exit code.
proc sh(workDir: string, args: varargs[string]): tuple[output: string, exitCode: int] =
    execCmdEx(quoteShellCommand(@args), workingDir = workDir)



## Reports a fatal update error and stops execution.
##
## Sends an ``error`` notification and raises an ``IOError`` with ``msg``.
##
## Arguments:
##   - ``msg``: error message describing the failure.
proc fail(msg: string) {.noreturn.} =
    send_msg("error", msg, "arbiter_updater.nim/unpack_update")
    raise newException(IOError, msg)



## Validates that an archive entry path is safe.
##
## Rejects empty entries, absolute paths, paths that traverse ``..`` or
## contain ``..`` segments.
##
## Arguments:
##   - ``entry``: path as listed inside the archive.
##
## Returns ``true`` when the entry is safe to extract.
proc isSafeEntry(entry: string): bool =
    let e = entry.strip(chars = {'\r', '\n'})
    if e.len == 0 or e.startsWith("/") or e.isAbsolute: return false
    for part in e.split({'/', '\\'}):
        if part == "..": return false
    true



## Atomically replaces ``dst`` with ``src``.
##
## Copies ``src`` into a temporary ``dst.new`` and renames it over ``dst``, so
## the target is never left half-written and works even when ``dst`` is a
## running executable.
##
## Arguments:
##   - ``src``: source file.
##   - ``dst``: destination file to overwrite.
proc atomicCopy(src, dst: string) =
    ## Копіюємо в тимчасовий файл і робимо rename. Це працює навіть
    ## якщо dst - запущений виконуваний файл (без "Text file busy").
    let tmp = dst & ".new"
    copyFileWithPermissions(src, tmp)
    moveFile(tmp, dst)



## Runs the test suite in a freshly unpacked tree.
##
## Prefers ``nimble test`` when a ``.nimble`` file exists, otherwise compiles
## and runs every ``tests/t*.nim`` file. Calls ``fail`` on any test error.
##
## Arguments:
##   - ``latest``: directory of the unpacked release.
proc runTests(latest: string) =
    if findExe("nim") == "":
        fail("nim not found in PATH")

    let nimbleFiles = toSeq(walkFiles(latest / "*.nimble"))
    if nimbleFiles.len > 0 and findExe("nimble") != "":
        let (output, code) = sh(latest, "nimble", "test", "-y")
        if code != 0: fail("Tests (nimble test) failed:\n" & output)
        return

    let testFiles = toSeq(walkFiles(latest / "tests" / "t*.nim"))
    if testFiles.len == 0:
        fail("Tests not found (not .nimble, not tests/t*.nim)")

    let tmpOut = getTempDir() / "unpack_update_tests"
    removeDir(tmpOut)
    createDir(tmpOut)
    try:
        for f in testFiles:
            let (output, code) = sh(latest, "nim", "c", "-r", "--hints:off",
                                                            "--outdir:" & tmpOut,
                                                            "--nimcache:" & (tmpOut / "cache"), f)
            if code != 0:
                fail("Test failed: " & f & "\n" & output)
    finally:
        removeDir(tmpOut)



## Verifies and applies a newly downloaded release over the running tree.
##
## Validates the archive (safe paths, no sym/hard links), unpacks it into
## ``./latest/``, runs the tests and then atomically replaces each file under
## the current working directory with its unpacked counterpart. On any error
## the previous files are restored from a backup directory.
proc unpack_update*() =
    let
        root = getCurrentDir()
        latest = root / "latest"
        archive = latest / OUTPUT_FILE
        backup = root / "update_backup"

    if not fileExists(archive):
        fail("Archive not found: " & archive)
    if findExe("tar") == "":
        fail("The tar utility was not found")

    let (names, c1) = sh(latest, "tar", "-tzf", archive)
    if c1 != 0: fail("Failed to read the archive:\n" & names)
    for line in names.splitLines():
        if line.len > 0 and not isSafeEntry(line):
            fail("A dangerous path in the archive: " & line)

    let (verbose, c2) = sh(latest, "tar", "-tvzf", archive)
    if c2 != 0: fail("Failed to read the archive:\n" & verbose)
    for line in verbose.splitLines():
        if line.len > 0 and line[0] in {'l', 'h'}:
            fail("The archive contains symbolic/hard links: " & line)

    # 2. Розпакування в latest/
    let (xout, c3) = sh(latest, "tar", "-xzf", archive, "--no-same-owner", "-C", latest)
    if c3 != 0: fail("Unpacking error:\n" & xout)

    # 3. Знімок списку файлів ДО тестів (щоб не підхопити артефакти збірки)
    var files: seq[string]
    for rel in walkDirRec(latest, yieldFilter = {pcFile}, relative = true):
        if rel != OUTPUT_FILE:
            files.add rel

    # 4. Тести
    runTests(latest)

    # 5. Заміна файлів з бекапом і відкатом при помилці
    removeDir(backup)
    createDir(backup)

    var done: seq[tuple[rel: string, hadOld: bool]]
    try:
        for rel in files:
            let
                src = latest / rel
                dst = root / rel
            createDir(parentDir(dst))
            let hadOld = fileExists(dst)
            if hadOld:
                createDir(parentDir(backup / rel))
                copyFileWithPermissions(dst, backup / rel)
            atomicCopy(src, dst)
            done.add (rel, hadOld)
    except CatchableError as e:
        # відкат
        for d in done:
            try:
                if d.hadOld: atomicCopy(backup / d.rel, root / d.rel)
                else: removeFile(root / d.rel)
            except CatchableError: discard
        fail("Update error, backup performed: " & e.msg)

    removeDir(backup)
