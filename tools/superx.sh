#!/bin/bash
# Starts, stops and shows the programs of a SuperX instance: one of them, or
# all of them in the order they need each other.
#
#   tools/superx.sh start             all: the database, the kernel, the modules
#   tools/superx.sh start dashboard   one of them
#   tools/superx.sh stop              all, in the opposite order
#   tools/superx.sh restart kernel
#   tools/superx.sh status
#
# The names: database, kernel, claude-code, antigravity, dashboard.
# SUPERX_HOME is the instance (~/.superx when not set), SUPERX_BIN the folder
# of the programs (~/.local/bin when not set).
set -u

ALL="database kernel claude-code antigravity dashboard"
INSTANCE="${SUPERX_HOME:-$HOME/.superx}"
BIN="${SUPERX_BIN:-$HOME/.local/bin}"
WAIT_SECS=60

say() { printf '%-12s %s\n' "$1" "$2"; }

# A value of the instance's parameter file.
param() {
  python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))[sys.argv[2]])' \
    "$INSTANCE/params/superx.json" "$1"
}

program() {
  case "$1" in
    kernel) echo "$BIN/superx" ;;
    *) echo "$BIN/superx-$1" ;;
  esac
}

# The database's process: the one that serves this instance's datastore.
database_pid() {
  ps -axo pid=,command= | awk -v store="rocksdb:$STORE" \
    '$2 ~ /(^|\/)surreal$/ && $3 == "start" &&
     substr($0, length($0) - length(store) + 1) == store { print $1 }'
}

database_answers() { curl -s -f -m 2 -o /dev/null "http://$ADDRESS/health"; }

database_start() {
  if [ -n "$(database_pid)" ] && database_answers; then
    say database "already running (pid $(database_pid), $ADDRESS)"
    return 0
  fi
  if [ ! -d "$STORE" ]; then
    say database "there is no datastore at $STORE: run superx --initialize first"
    return 1
  fi
  if [ -z "$(database_pid)" ]; then
    nohup surreal start --bind "$ADDRESS" "rocksdb:$STORE" \
      >>"$INSTANCE/logs/surreal.log" 2>&1 </dev/null &
  fi
  for _ in $(seq "$WAIT_SECS"); do
    if database_answers; then
      say database "running (pid $(database_pid), $ADDRESS)"
      return 0
    fi
    sleep 1
  done
  say database "does not answer after $WAIT_SECS s: see $INSTANCE/logs/surreal.log"
  return 1
}

database_stop() {
  local pid
  pid="$(database_pid)"
  if [ -z "$pid" ]; then
    say database "not running"
    return 0
  fi
  kill -TERM "$pid" || return 1
  for _ in $(seq "$WAIT_SECS"); do
    if [ -z "$(database_pid)" ]; then
      say database "stopped (pid $pid)"
      return 0
    fi
    sleep 1
  done
  say database "still stopping after $WAIT_SECS s (pid $pid)"
  return 1
}

database_status() {
  local pid
  pid="$(database_pid)"
  if [ -n "$pid" ] && database_answers; then
    say database "running (pid $pid, $ADDRESS)"
  elif [ -n "$pid" ]; then
    say database "does not answer (pid $pid, $ADDRESS)"
    return 1
  else
    say database "not running"
    return 1
  fi
}

# One verb for one of the programs; its own first line is the answer.
one() {
  local verb="$1" name="$2" text code
  if [ "$name" = database ]; then
    "database_$verb"
    return
  fi
  text="$("$(program "$name")" --home "$INSTANCE" "$verb" </dev/null 2>&1)"
  code=$?
  say "$name" "$(printf '%s\n' "$text" | head -1)"
  [ "$code" -eq 0 ] || printf '%s\n' "$text" | tail -n +2
  return "$code"
}

backwards() {
  local out="" name
  for name in $1; do out="$name $out"; done
  echo "$out"
}

each() {
  local verb="$1" name failed=0
  for name in $2; do
    if ! one "$verb" "$name"; then
      failed=1
      # Nothing after the database can start without it.
      [ "$verb $name" = "start database" ] && return 1
    fi
  done
  return "$failed"
}

usage() {
  echo "usage: tools/superx.sh start|stop|restart|status [$(echo "$ALL" | tr ' ' '|')]" >&2
  exit 2
}

[ $# -ge 1 ] && [ $# -le 2 ] || usage
names="${2:-$ALL}"
if [ "$names" != "$ALL" ]; then
  case " $ALL " in *" $names "*) ;; *) usage ;; esac
fi

endpoint="$(param endpoint)" && STORE="$(param data_dir)" || exit 1
ADDRESS="${endpoint#*://}"
case "$STORE" in /*) ;; *) STORE="$INSTANCE/$STORE" ;; esac

case "$1" in
  start | status) each "$1" "$names" ;;
  stop) each stop "$(backwards "$names")" ;;
  restart) each stop "$(backwards "$names")" && each start "$names" ;;
  *) usage ;;
esac
