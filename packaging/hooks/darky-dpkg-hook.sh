#!/bin/sh
# Darky: keep the zsh shell integration included after apt/dpkg changes.
zshrc=/etc/zsh/zshrc
hook_dir=/etc/zsh/zshrc.d
hook="$hook_dir/00-darky-osc7.zsh"
if [ -f "$zshrc" ]; then
  if grep -Fq 'for __darky_hook in /etc/zsh/zshrc.d/*.zsh; do' "$zshrc"; then
    sed 's|for __darky_hook in /etc/zsh/zshrc.d/\*\.zsh; do|for __darky_hook in /etc/zsh/zshrc.d/*.zsh(N); do|' "$zshrc" >"$zshrc.darky-tmp" &&
      mv -f "$zshrc.darky-tmp" "$zshrc"
  fi
  if ! grep -q 'Darky shell integration' "$zshrc"; then
    {
      printf '\n# Darky shell integration: 00-darky-osc7.zsh\n'
      printf 'for __darky_hook in /etc/zsh/zshrc.d/*.zsh(N); do\n'
      printf '  [ -r "$__darky_hook" ] && source "$__darky_hook"\n'
      printf 'done\n'
      printf 'unset __darky_hook\n'
    } >>"$zshrc"
  fi
fi
if [ "$(id -u)" = 0 ] && [ -d "$hook_dir" ] && [ ! -e "$hook" ]; then
  cat >"$hook" <<'ZSH'
# Darky: report CWD (OSC 7) and OSC 133 shell integration markers.
__darky_osc7_encode() {
  setopt localoptions nomultibyte
  local LC_ALL=C
  local __darky_in="$1"
  local __darky_out=
  local __darky_ch
  while [ -n "$__darky_in" ]; do
    __darky_ch=${__darky_in%"${__darky_in#?}"}
    __darky_in=${__darky_in#?}
    case "$__darky_ch" in
      [A-Za-z0-9._~/-]) __darky_out=$__darky_out$__darky_ch ;;
      *) __darky_out=$__darky_out$(printf '%%%02X' "'$__darky_ch") ;;
    esac
  done
  printf '%s' "$__darky_out"
}
__darky_osc7_emit() {
  local __darky_host=${HOSTNAME:-}
  [ -n "$__darky_host" ] || __darky_host=$(uname -n 2>/dev/null)
  [ -n "$__darky_host" ] || __darky_host=darky
  printf '\033]7;file://%s%s\033\\' "$__darky_host" "$(__darky_osc7_encode "$PWD")"
}
__darky_precmd() {
  local __darky_status=$?
  printf '\033]133;D;%s\033\\' "$__darky_status"
  __darky_osc7_emit
  printf '\033]133;A\033\\\033]133;B\033\\'
  __darky_need_c=1
}
__darky_preexec() {
  if [ "${__darky_need_c-0}" = 1 ]; then
    __darky_need_c=0
    printf '\033]133;C\033\\'
  fi
}
if [ "${__darky_hooks_installed-0}" != 1 ]; then
  autoload -Uz add-zsh-hook 2>/dev/null && {
    add-zsh-hook precmd __darky_precmd
    add-zsh-hook preexec __darky_preexec
  }
  __darky_hooks_installed=1
fi
ZSH
fi
# Keep familiar command names after fdfind/batcat get installed by the dev pack.
for pair in "fd:fdfind" "bat:batcat"; do
  name=${pair%%:*}
  target=${pair##*:}
  if [ ! -e "/usr/bin/$name" ] && [ ! -L "/usr/bin/$name" ] && [ -x "/usr/bin/$target" ]; then
    ln -s "$target" "/usr/bin/$name" 2>/dev/null || true
  fi
done
exit 0
