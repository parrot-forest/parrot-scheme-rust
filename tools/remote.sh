#!/usr/bin/env bash
# 本机只同步和显示结果；所有构建与测试均通过远端隔离环境执行。
set -euo pipefail
SCHEME_ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
SCHEME_HOST="${SCHEME_REMOTE_HOST:?configure the dedicated SSH host}"
SCHEME_SSH_PORT="${SCHEME_SSH_PORT:-22}"
SCHEME_REMOTE_ROOT="${SCHEME_REMOTE_ROOT:?set the absolute remote workspace}"
SCHEME_SOCKET="${SCHEME_SSH_CONTROL_PATH:-/private/tmp/parrot-scheme-build-ssh.sock}"
SCHEME_SSH=(ssh -S "$SCHEME_SOCKET" -p "$SCHEME_SSH_PORT" -o UserKnownHostsFile=/private/tmp/parrot-scheme-build-known-hosts -o StrictHostKeyChecking=accept-new)
case "${1:-}" in
  sync)
    rsync -a -e "ssh -S $SCHEME_SOCKET -p $SCHEME_SSH_PORT -o UserKnownHostsFile=/private/tmp/parrot-scheme-build-known-hosts -o StrictHostKeyChecking=accept-new" \
      "$SCHEME_ROOT/tools/check_progress_sync.py" "$SCHEME_HOST:$SCHEME_REMOTE_ROOT/.env/check-progress-sync.py"
    SCHEME_PROGRESS_SHA=$("${SCHEME_SSH[@]}" "$SCHEME_HOST" "cd $SCHEME_REMOTE_ROOT && python3 .env/check-progress-sync.py --fingerprint" < "$SCHEME_ROOT/docs/progress/current.json")
    printf -v SCHEME_LOCK_FILE '%q' "${SCHEME_REMOTE_ROOT%/}/.env/release-source.lock"
    printf -v SCHEME_SYNC_CHECK '%q' "${SCHEME_REMOTE_ROOT%/}/.env/check-progress-sync.py"
    [[ $SCHEME_PROGRESS_SHA == missing || $SCHEME_PROGRESS_SHA =~ ^[0-9a-f]{64}$ ]]
    # Cargo默认按mtime判断输入新旧；内容变化的接收文件必须使用远端当前时间。
    rsync -a --checksum --no-times --exclude target --exclude .env --exclude .git --exclude docs/evidence --exclude docs/progress/evidence --exclude docs/progress/checkpoints --exclude .runtime/test-catalog --exclude '**/classes/' --exclude '*.class' --exclude .DS_Store --exclude '._*' \
      --rsync-path="flock --exclusive $SCHEME_LOCK_FILE python3 $SCHEME_SYNC_CHECK --receive $SCHEME_PROGRESS_SHA" \
      -e "ssh -S $SCHEME_SOCKET -p $SCHEME_SSH_PORT -o UserKnownHostsFile=/private/tmp/parrot-scheme-build-known-hosts -o StrictHostKeyChecking=accept-new" \
      "$SCHEME_ROOT/" "$SCHEME_HOST:$SCHEME_REMOTE_ROOT/"
    ;;
  run)
    shift
    printf -v SCHEME_COMMAND '%q ' "$@"
    "${SCHEME_SSH[@]}" "$SCHEME_HOST" "cd $SCHEME_REMOTE_ROOT && bash tools/env-run.sh $SCHEME_COMMAND"
    ;;
  pull-evidence)
    rsync -a -e "ssh -S $SCHEME_SOCKET -p $SCHEME_SSH_PORT -o UserKnownHostsFile=/private/tmp/parrot-scheme-build-known-hosts -o StrictHostKeyChecking=accept-new" \
      "$SCHEME_HOST:$SCHEME_REMOTE_ROOT/docs/evidence/" "$SCHEME_ROOT/docs/evidence/"
    ;;
  *) printf '%s\n' '用法：bash tools/remote.sh sync | run <命令> [参数...] | pull-evidence' >&2; exit 2 ;;
esac
