#!/bin/sh
# What a process in this launchd context can reach. Usage: probe.sh <label> <out dir>
# Build first: cc -fobjc-arc -Wno-deprecated-declarations -o probe probe.m \
#   -framework Foundation -framework Metal -framework Security
# Run in the dead-bootstrap context:   launchctl bsexec <pid of a user/501 service> ./probe.sh bsexec <out>
# Run as a gui/501 or user/501 job:    launchctl bootstrap gui/501 <plist whose ProgramArguments run this>
D=$(cd "$(dirname "$0")" && pwd); out="$2/$1.txt"; exec >"$out.tmp" 2>&1
echo "managername $(launchctl managername)"
"$D/probe" "$HOME/Library/Keychains/login.keychain-db"
printf boot-probe | pbcopy; echo "pbcopy_roundtrip $([ "$(pbpaste 2>/dev/null)" = boot-probe ] && echo ok || echo FAILED)"
sandbox-exec -p '(version 1)(allow default)' /usr/bin/true && echo "sandbox_exec ok" || echo "sandbox_exec FAILED"
# Locked keychain read with no UI: a scratch keychain, never the owner's.
kc="$2/scratch-$1.keychain-db"; rm -f "$kc"
security create-keychain -p scratch "$kc" && security add-generic-password -a probe -s boot-probe -w value "$kc" &&
  security lock-keychain "$kc"
security find-generic-password -s boot-probe -w "$kc" >/dev/null 2>"$2/kc-$1.err"
echo "locked_keychain_read exit=$? $(tr '\n' ' ' <"$2/kc-$1.err")"; security delete-keychain "$kc" 2>/dev/null
# Claude Code's sign-in, without printing who.
echo "claude_auth $(claude auth status 2>&1 | grep -o '"loggedIn": *[a-z]*')"
# A setsid child that must outlive this job.
perl -MPOSIX -e 'POSIX::setsid(); exec "/bin/sh","-c","sleep 20; echo survived >'"$2"'/child-'"$1"'.txt"' </dev/null >/dev/null 2>&1 &
mv "$out.tmp" "$out"
