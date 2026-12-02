## Connector — the network entry point to the arbiter.
##
## The Rust client dials this server over its WireGuard address and drives the
## arbiter through it. Every function the client may call is listed in the
## dispatch table below and reached by name through a `case`, so the surface the
## client can touch is exactly the set of commands here and nothing more.
##
## Security model
## --------------
## Trust is bootstrapped out of band: the client is given the server's Ed25519
## public key (its "pin") and the server is given the client's public key in its
## allowlist. There is no CA and no third party in the path. Sessions are
## mutually authenticated and every record is sealed with AES-256-GCM, so an
## attacker who controls the network can neither read the traffic nor
## impersonate either end. See `connector_handshake` for the key exchange.
##
## Command surface
## ---------------
## Commands are grouped by the module they drive. Names use a `module.action`
## form (`nginx.create`, `systemd.restart`) because a flat namespace of 34 verbs
## is ambiguous: `create` alone could mean a systemd unit, an nginx site or a
## config entry.
##
## A command's arguments are positional and are parsed per command. Where an
## arbiter function takes an `int32` flag that is really a boolean (the nginx
## tunables), the client passes `1`/`0`; where a parameter defaults to "all",
## omitting it selects that default.

import std/[json, net, os, strutils, times]

import connector_commands
import connector_crypto as crenc
import connector_identity
import connector_protocol
import connector_session

import arbiter_updater
import common
import conf
import mailer
import metric
import nginx
import systemd

export connector_commands.CommandResult

# ---------------------------------------------------------------------------
# Argument helpers
# ---------------------------------------------------------------------------

proc need(args: Args, count: int, usage: string) =
  ## Enforces a minimum argument count so callers get the usage line instead of
  ## an index error.
  if args.values.len < count:
    raise newException(CommandError, "usage: " & usage)

proc argInt(args: Args, index: int, usage: string): int =
  need(args, index + 1, usage)
  try:
    result = parseInt(args.values[index].strip)
  except ValueError:
    raise newException(CommandError,
      "expected an integer for argument " & $(index + 1) & " in: " & usage)

proc argInt32(args: Args, index: int, usage: string): int32 =
  result = int32(argInt(args, index, usage))

proc optionalInt32(args: Args, index: int, default: int32): int32 =
  ## Reads an optional integer, falling back to the arbiter's own default when
  ## the argument is absent or unparseable.
  if args.values.len <= index or args.values[index].len == 0:
    return default
  try:
    result = int32(parseInt(args.values[index].strip))
  except ValueError:
    return default

proc argString(args: Args, index: int, usage: string): string =
  need(args, index + 1, usage)
  args.values[index]

proc optionalString(args: Args, index: int, default: string): string =
  if args.values.len <= index:
    return default
  args.values[index]

proc okText(text: string): CommandResult =
  CommandResult(ok: true, text: text)

proc okFlag(ok: bool, text: string): CommandResult =
  CommandResult(ok: ok, text: text)

proc fromCode(code: int, what: string): CommandResult =
  ## Maps an arbiter `int` return code onto a response. The arbiter modules
  ## return 0 for success and non-zero for failure.
  if code == 0:
    CommandResult(ok: true, text: what & ": ok")
  else:
    CommandResult(ok: false, text: what & " failed (exit " & $code & ")")

# ---------------------------------------------------------------------------
# Catalog (declared here because dispatch reports it)
# ---------------------------------------------------------------------------

proc catalog*(): seq[CommandSpec] {.gcsafe.} =
  ## The command list advertised to clients. Kept next to the dispatch table so
  ## that adding a command means editing both in one place.
  @[
    CommandSpec(name: "updater.need", args: "",
                summary: "report whether a release update is available"),
    CommandSpec(name: "updater.run", args: "",
                summary: "download and apply the latest release"),

    CommandSpec(name: "common.processes", args: "",
                summary: "list registered processes"),
    CommandSpec(name: "common.add-process", args: "<name>",
                summary: "register a process"),
    CommandSpec(name: "common.remove-process", args: "<name>",
                summary: "unregister a process"),

    CommandSpec(name: "conf.add", args: "<param> <value>",
                summary: "add a configuration entry"),
    CommandSpec(name: "conf.read", args: "[param]",
                summary: "read configuration (default: all)"),
    CommandSpec(name: "conf.update", args: "<param> <value>",
                summary: "change a configuration entry"),

    CommandSpec(name: "systemd.create",
                args: "<name> <user> <working_dir> <exec_start> " &
                      "[restart_sec] [memory_limit]",
                summary: "write and enable a unit"),
    CommandSpec(name: "systemd.read", args: "<name> [param]",
                summary: "read a unit"),
    CommandSpec(name: "systemd.update", args: "<name> <param> <value>",
                summary: "change a unit field"),
    CommandSpec(name: "systemd.delete", args: "<name>",
                summary: "remove a unit"),
    CommandSpec(name: "systemd.reload", args: "",
                summary: "daemon-reload"),
    CommandSpec(name: "systemd.reenable", args: "<name>",
                summary: "disable then enable a unit"),
    CommandSpec(name: "systemd.restart", args: "<name>",
                summary: "restart a unit"),
    CommandSpec(name: "systemd.enable", args: "<name>",
                summary: "enable a unit at boot"),
    CommandSpec(name: "systemd.disable", args: "<name>",
                summary: "disable a unit at boot"),
    CommandSpec(name: "systemd.logs", args: "<name> [lines]",
                summary: "recent journal entries"),
    CommandSpec(name: "systemd.status", args: "<name>",
                summary: "unit status"),

    CommandSpec(name: "nginx.create",
                args: "<domain> <ssl> <port> [tunables...]",
                summary: "write a site and return its id"),
    CommandSpec(name: "nginx.read", args: "<domain> [param]",
                summary: "read a site"),
    CommandSpec(name: "nginx.update", args: "<domain> <old> <new>",
                summary: "change a site field"),
    CommandSpec(name: "nginx.delete", args: "<domain>",
                summary: "remove a site"),
    CommandSpec(name: "nginx.test", args: "",
                summary: "validate configuration"),
    CommandSpec(name: "nginx.reload", args: "", summary: "reload nginx"),
    CommandSpec(name: "nginx.restart", args: "", summary: "restart nginx"),
    CommandSpec(name: "nginx.start", args: "", summary: "start nginx"),
    CommandSpec(name: "nginx.stop", args: "", summary: "stop nginx"),
    CommandSpec(name: "nginx.enable-site", args: "<domain>",
                summary: "symlink a site into sites-enabled"),
    CommandSpec(name: "nginx.disable-site", args: "<domain>",
                summary: "remove a site from sites-enabled"),
    CommandSpec(name: "nginx.site-enabled", args: "<domain>",
                summary: "report whether a site is enabled"),
    CommandSpec(name: "nginx.logs", args: "[error|access] [lines]",
                summary: "read nginx logs"),
    CommandSpec(name: "nginx.status", args: "", summary: "service status"),

    CommandSpec(name: "metric.data", args: "<process_name>",
                summary: "CPU and memory samples for a process"),

    CommandSpec(name: "mailer.send",
                args: "<category> <message> <module> [log]",
                summary: "queue a notification"),

    CommandSpec(name: "session.whoami", args: "",
                summary: "the caller's public key"),
    CommandSpec(name: "session.uptime", args: "",
                summary: "how long the connector has been running"),
    CommandSpec(name: "session.version", args: "",
                summary: "protocol version"),
    CommandSpec(name: "session.commands", args: "",
                summary: "this catalog"),
    CommandSpec(name: "session.ping", args: "",
                summary: "liveness check"),
  ]

proc commandNames*(): seq[string] {.gcsafe.} =
  ## Just the names, for typo suggestions.
  for spec in catalog():
    result.add spec.name

proc describeCatalog*(): string {.gcsafe.} =
  ## Renders the catalog as the lines the client prints: the command with its
  ## argument hint, then an indented summary.
  var lines: seq[string]
  for spec in catalog():
    var line = spec.name
    if spec.args.len > 0:
      line.add " " & spec.args
    lines.add line
    lines.add "    " & spec.summary
  result = lines.join("\n")

# ---------------------------------------------------------------------------
# Dispatch
# ---------------------------------------------------------------------------

proc dispatch*(command: string, args: Args,
               peerKey: string): CommandResult {.gcsafe.} =
  ## Routes one request to its handler.
  ##
  ## `peerKey` is the verified public key of the caller, hex encoded. It is what
  ## `session.whoami` reports, so an operator can tell which allowlisted client
  ## is connected.
  ##
  ## Handlers raise `CommandError` for caller mistakes; that becomes an
  ## `ok = false` response carrying the message, which is why a bad argument does
  ## not tear down the connection.
  ##
  ## The arbiter modules below are ordinary single-threaded code: they predate
  ## any concurrent caller, so none carries a `{.gcsafe.}` annotation and the
  ## compiler cannot vouch for them. The audit behind the `{.gcsafe.}` block: the
  ## only module-level state in them is immutable `let` paths derived from
  ## `$HOME` (mailer, metric, conf), and every database call opens and closes its
  ## own connection instead of sharing a handle — so concurrent handlers touch no
  ## shared mutable state. If a future change adds a module-level `var` or caches
  ## a DbConn, this is the block that must be revisited.
  {.gcsafe.}:
    case command
    of "session.ping":
      return okText("pong")

    of "session.version":
      return okText("connector/1")

    of "session.whoami":
      return okText(peerKey)

    of "session.uptime":
      return okText("connector has been up for " & $uptimeSeconds() & "s")

    of "session.commands":
      return okText(describeCatalog())

    # -- arbiter_updater ---------------------------------------------------
    of "updater.need":
      if isNeedUpdate():
        return okText("update available")
      return okText("up to date")

    of "updater.run":
      update()
      return okText("update finished; restart the connector to use the new build")

    # -- common ------------------------------------------------------------
    of "common.processes":
      let processes = getProcesses()
      if processes.len == 0:
        return okText("(no processes registered)")
      return okText(processes.join("\n"))

    of "common.add-process":
      const usage = "common.add-process <name>"
      let name = argString(args, 0, usage)
      addProcess(name)
      return okText("process added: " & name)

    of "common.remove-process":
      const usage = "common.remove-process <name>"
      let name = argString(args, 0, usage)
      removeProcess(name)
      return okText("process removed: " & name)

    # -- conf --------------------------------------------------------------
    of "conf.add":
      const usage = "conf.add <param> <value>"
      let param = argString(args, 0, usage)
      let value = argString(args, 1, usage)
      addConf(param, value)
      return okText("conf added: " & param)

    of "conf.read":
      return okText(readConf(optionalString(args, 0, "all")))

    of "conf.update":
      const usage = "conf.update <param> <value>"
      let param = argString(args, 0, usage)
      let value = argString(args, 1, usage)
      updateConf(param, value)
      return okText("conf updated: " & param)

    # -- systemd -----------------------------------------------------------
    of "systemd.create":
      const usage = "systemd.create <name> <user> <working_dir> <exec_start> " &
                    "[restart_sec] [memory_limit]"
      return fromCode(createSystemd(
        argString(args, 0, usage),
        argString(args, 1, usage),
        argString(args, 2, usage),
        argString(args, 3, usage),
        optionalInt32(args, 4, 5),
        optionalInt32(args, 5, 0)), "systemd.create")

    of "systemd.read":
      const usage = "systemd.read <name> [param]"
      return okText(readSystemd(argString(args, 0, usage),
                                optionalString(args, 1, "all")))

    of "systemd.update":
      const usage = "systemd.update <name> <param> <value>"
      return fromCode(updateSystemd(
        argString(args, 0, usage),
        argString(args, 1, usage),
        argString(args, 2, usage)), "systemd.update")

    of "systemd.delete":
      const usage = "systemd.delete <name>"
      return fromCode(deleteSystemd(argString(args, 0, usage)),
                      "systemd.delete")

    of "systemd.reload":
      return fromCode(reloadSystemd(), "systemd.reload")

    of "systemd.reenable":
      const usage = "systemd.reenable <name>"
      return fromCode(reenableSystemd(argString(args, 0, usage)),
                      "systemd.reenable")

    of "systemd.restart":
      const usage = "systemd.restart <name>"
      return fromCode(restartSystemd(argString(args, 0, usage)),
                      "systemd.restart")

    of "systemd.enable":
      const usage = "systemd.enable <name>"
      return fromCode(enableSystemd(argString(args, 0, usage)),
                      "systemd.enable")

    of "systemd.disable":
      const usage = "systemd.disable <name>"
      return fromCode(disableSystemd(argString(args, 0, usage)),
                      "systemd.disable")

    of "systemd.logs":
      const usage = "systemd.logs <name> [lines]"
      return okText(viewLogsSystemd(argString(args, 0, usage),
                                    optionalInt32(args, 1, 50)))

    of "systemd.status":
      const usage = "systemd.status <name>"
      return okText(viewStatusSystemd(argString(args, 0, usage)))

    # -- nginx -------------------------------------------------------------
    of "nginx.create":
      const usage = "nginx.create <domain> <ssl> <port> [client_max_body_mb] " &
                    "[connect_timeout] [send_timeout] [read_timeout] " &
                    "[keepalive_timeout] [hsts_max_age] [gzip_min_length] " &
                    "[proxy_buffering_off] [access_log] [error_log] " &
                    "[auth_basic_file]"
      return fromCode(createNginx(
        argString(args, 0, usage),
        argString(args, 1, usage),
        argInt32(args, 2, usage),
        optionalInt32(args, 3, 0),
        optionalInt32(args, 4, 0),
        optionalInt32(args, 5, 0),
        optionalInt32(args, 6, 0),
        optionalInt32(args, 7, 0),
        optionalInt32(args, 8, 0),
        optionalInt32(args, 9, 0),
        optionalInt32(args, 10, 0),
        optionalString(args, 11, ""),
        optionalString(args, 12, ""),
        optionalString(args, 13, "")), "nginx.create")

    of "nginx.read":
      const usage = "nginx.read <domain> [param]"
      return okText(readNginx(argString(args, 0, usage),
                              optionalString(args, 1, "all")))

    of "nginx.update":
      const usage = "nginx.update <domain> <old_value> <new_value>"
      return fromCode(updateNginx(
        argString(args, 0, usage),
        argString(args, 1, usage),
        argString(args, 2, usage)), "nginx.update")

    of "nginx.delete":
      const usage = "nginx.delete <domain>"
      return fromCode(deleteNginx(argString(args, 0, usage)), "nginx.delete")

    of "nginx.test":
      let (output, code) = testNginx()
      return okFlag(code == 0, output)

    of "nginx.reload":
      return fromCode(reloadNginx(), "nginx.reload")

    of "nginx.restart":
      return fromCode(restartNginx(), "nginx.restart")

    of "nginx.start":
      return fromCode(startNginx(), "nginx.start")

    of "nginx.stop":
      return fromCode(stopNginx(), "nginx.stop")

    of "nginx.enable-site":
      const usage = "nginx.enable-site <domain>"
      return fromCode(enableSite(argString(args, 0, usage)),
                      "nginx.enable-site")

    of "nginx.disable-site":
      const usage = "nginx.disable-site <domain>"
      return fromCode(disableSite(argString(args, 0, usage)),
                      "nginx.disable-site")

    of "nginx.site-enabled":
      const usage = "nginx.site-enabled <domain>"
      let domain = argString(args, 0, usage)
      if isSiteEnabled(domain):
        return okText("enabled: " & domain)
      return okText("disabled: " & domain)

    of "nginx.logs":
      return okText(viewLogs(optionalString(args, 0, "error"),
                             optionalInt32(args, 1, 100)))

    of "nginx.status":
      return okText(viewStatus())

    # -- metric ------------------------------------------------------------
    of "metric.data":
      const usage = "metric.data <process_name>"
      return okText($getData(argString(args, 0, usage)))

    # -- mailer ------------------------------------------------------------
    of "mailer.send":
      const usage = "mailer.send <category> <message> <module> [log]"
      sendMsg(
        argString(args, 0, usage),
        argString(args, 1, usage),
        argString(args, 2, usage),
        optionalString(args, 3, ""))
      return okText("message queued")

    else:
      let suggestion = suggestFrom(command, commandNames())
      if suggestion.len > 0:
        raise newException(CommandError,
          "unknown command: " & command &
          " (did you mean '" & suggestion & "'?)")
      raise newException(CommandError, "unknown command: " & command)

# ---------------------------------------------------------------------------
# Reporting and startup
# ---------------------------------------------------------------------------

proc report*(message: string) =
  ## Timestamped stderr logging. Stdout stays clean so the process can run under
  ## a supervisor that parses it.
  stderr.writeLine("[" & getTime().utc.format("yyyy-MM-dd' 'HH:mm:ss'Z'") &
                   "] " & message)

proc serveConnector*(bindHost: string, port: int, identityPath: string,
                     allowed: seq[string], verbose = false,
                     maxConnections = 64,
                     handshakeTimeoutMs = 10_000): int =
  ## Opens the listener and serves until the process is signalled.
  ##
  ## Returns non-zero only for a startup failure; per-connection errors are
  ## logged and the accept loop continues.
  ##
  ## Refusing to start with an empty allowlist matters: a connector with no
  ## authorised clients is either misconfigured or about to be, and starting
  ## anyway would leave a listening socket that looks healthy but can never
  ## authenticate anyone.
  if allowed.len == 0:
    report("refusing to start with an empty allowlist: no client could connect")
    return 2

  var identity: Identity
  try:
    identity = loadOrCreateIdentity(identityPath)
  except CatchableError as exc:
    report("identity: " & exc.msg)
    return 2

  var server: Socket
  try:
    server = newSocket(buffered = false)
    server.setSockOpt(OptReuseAddr, true)
    server.bindAddr(Port(port), bindHost)
    server.listen()
  except CatchableError as exc:
    report("cannot listen on " & bindHost & ":" & $port & ": " & exc.msg)
    return 1

  newWorkerPool(identity, allowed,
                proc(command: string, args: seq[string],
                     peerKey: string): CommandResult {.gcsafe.} =
                  dispatch(command, Args(values: args), peerKey),
                verbose, handshakeTimeoutMs)

  report("connector listening on " & bindHost & ":" & $port)
  report("identity    " & crenc.toHex(identity.publicKey))
  report("clients pin this key with: --pin " & crenc.toHex(identity.publicKey))
  report("authorised clients: " & $allowed.len)

  while true:
    var client: Socket
    var peerAddress = "unknown"
    try:
      server.acceptAddr(client, peerAddress)
    except CatchableError as exc:
      report("accept failed: " & exc.msg)
      continue

    if not acceptSession(client, peerAddress, maxConnections):
      report("refusing " & peerAddress & ": connection limit reached")
      try:
        client.close()
      except CatchableError:
        discard

# ---------------------------------------------------------------------------
# Command line
# ---------------------------------------------------------------------------

const Usage = """
connector — authenticated command channel for the arbiter

Usage: connector [options]

Options:
  --bind <host>            address to listen on (default: 0.0.0.0)
  --port <n>               TCP port to listen on (default: 7447)
  --identity <path>        Ed25519 seed file (default: ~/.connector/server.key)
  --allow <hexkey>         client public key to accept (repeatable)
  --allow-file <path>      file of client keys, one per line, # starts a comment
  --max-connections <n>    concurrent connection limit (default: 64)
  --handshake-timeout <ms> per-connection handshake deadline (default: 10000)
  --verbose                log every connection and command
  --print-key              print this server's public key and exit
  --help                   show this message

The `--print-key` value is the pin clients must pass as `--pin`. It is only
meaningful once `--identity` has been parsed, so it is handled after parsing
regardless of where it appears on the command line.
"""

type
  Config = object
    bindHost: string
    port: int
    identityPath: string
    allowed: seq[string]
    verbose: bool
    printKey: bool
    maxConnections: int
    handshakeTimeoutMs: int

proc defaultIdentityPath(): string =
  getEnv("HOME", ".") / ".connector" / "server.key"

proc parseConfig(): Config =
  ## Builds the run configuration. Defaults come first, then the arbiter config
  ## file, then the command line -- so an operator can set the deployment in
  ## config.toml (which is what systemd uses, since the unit starts the binary
  ## with no arguments) and still override any of it by hand for testing.
  result.bindHost = "0.0.0.0"
  result.port = 7447
  result.identityPath = defaultIdentityPath()
  result.allowed = @[]
  result.maxConnections = 64
  result.handshakeTimeoutMs = 10_000

  # Config-file layer. Absent keys simply leave the defaults in place; this is
  # the path systemd uses.
  let configPath = getEnv("HOME", ".") / ".config" / "varden" / "config.toml"
  if fileExists(configPath):
    for rawLine in lines(configPath):
      let line = rawLine.strip
      if line.len == 0 or line.startsWith("#") or '=' notin line:
        continue
      let parts = line.split('=', maxsplit = 1)
      let key = parts[0].strip
      let value = (if parts.len > 1: parts[1].strip else: "")
      case key
      of "connector_bind": result.bindHost = value
      of "connector_port":
        try: result.port = parseInt(value)
        except ValueError: discard
      of "connector_identity": result.identityPath = value
      of "connector_allow_file":
        if value.len > 0 and fileExists(value):
          for inner in lines(value):
            let cleaned = inner.split('#')[0].replace(" ", "").strip
            if cleaned.len == 0:
              continue
            try:
              let key = crenc.fromHex(cleaned)
              if key.len == PubKeyLen:
                result.allowed.add key
            except CatchableError:
              discard
      else: discard

  let argv = commandLineParams()
  var i = 0
  while i < argv.len:
    template needValue(): string =
      if i + 1 >= argv.len:
        stderr.writeLine("error: " & argv[i] & " requires a value")
        quit(2)
      i += 1
      argv[i]

    case argv[i]
    of "--bind": result.bindHost = needValue()
    of "--port": result.port = parseInt(needValue())
    of "--identity": result.identityPath = needValue()
    of "--allow":
      try:
        let key = crenc.fromHex(needValue())
        if key.len != PubKeyLen:
          stderr.writeLine("error: --allow key must be 64 hex characters")
          quit(2)
        result.allowed.add key
      except CatchableError as exc:
        stderr.writeLine("error: bad --allow key: " & exc.msg)
        quit(2)
    of "--allow-file":
      let path = needValue()
      for line in lines(path):
        let cleaned = line.split('#')[0].replace(" ", "").strip
        if cleaned.len == 0:
          continue
        try:
          let key = crenc.fromHex(cleaned)
          if key.len != PubKeyLen:
            stderr.writeLine("error: " & path & " has a key that is not 64 " &
                             "hex characters: " & cleaned)
            quit(2)
          result.allowed.add key
        except CatchableError as exc:
          stderr.writeLine("error: bad key in " & path & ": " & exc.msg)
          quit(2)
    of "--max-connections": result.maxConnections = parseInt(needValue())
    of "--handshake-timeout": result.handshakeTimeoutMs = parseInt(needValue())
    of "--verbose": result.verbose = true
    of "--print-key": result.printKey = true
    of "--help", "-h":
      echo Usage
      quit(0)
    else:
      stderr.writeLine("error: unknown option " & argv[i])
      stderr.writeLine(Usage)
      quit(2)
    i += 1

proc main() =
  let config = parseConfig()

  if config.printKey:
    # Deferred until after the whole command line is parsed: printing the key
    # while still reading arguments would hand out a pin from whichever
    # `--identity` happened to be the default rather than the one requested.
    try:
      echo crenc.toHex(loadOrCreateIdentity(config.identityPath).publicKey)
      quit(0)
    except CatchableError as exc:
      stderr.writeLine("error: " & exc.msg)
      quit(2)

  if config.allowed.len == 0:
    stderr.writeLine(
      "error: refusing to start without at least one authorised client.\n" &
      "       Generate a client identity, then pass its public key:\n" &
      "         connector --print-key --identity server.key\n" &
      "         connector --allow <that key>")
    quit(2)

  quit(serveConnector(config.bindHost, config.port, config.identityPath,
                      config.allowed, config.verbose,
                      config.maxConnections, config.handshakeTimeoutMs))

when isMainModule:
  main()
