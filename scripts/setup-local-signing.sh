#!/usr/bin/env bash
#
# One-time setup: create a stable self-signed code-signing identity so the
# locally built Handy fork keeps a constant code signature across rebuilds.
#
# Why: macOS TCC (Accessibility / Input Monitoring / Microphone / Speech) binds
# a permission grant to the app's code signature. An ad-hoc signature changes
# on every build, so the grant goes stale and Handy "waits for permission"
# after each rebuild. A stable cert fixes that — grant once, keep it forever.
#
# This does NOT weaken Gatekeeper. It signs an app you built yourself with a
# certificate you own, stored in a dedicated keychain (not your login keychain).
#
# Usage:
#   bash scripts/setup-local-signing.sh            # create identity + sign installed app
#   bash scripts/setup-local-signing.sh /path/to/Handy.app   # sign a specific bundle
set -euo pipefail

KC="$HOME/Library/Keychains/handy-codesign.keychain-db"
KCPW="handy-codesign"
CN="Handy Local Codesign"
APP="${1:-/Applications/Handy.app}"
# Entitlements must be re-applied on every sign: with hardened runtime
# (--options runtime), a bundle missing com.apple.security.device.audio-input
# is silently denied mic access by macOS with NO permission prompt.
ENT="$(cd "$(dirname "$0")/.." && pwd)/src-tauri/Entitlements.plist"

if security find-identity -v -p codesigning | grep -q "$CN"; then
  echo "==> Identity '$CN' already exists, skipping creation."
else
  echo "==> Creating self-signed code-signing certificate '$CN'..."
  WORK="$(mktemp -d)"
  trap 'rm -rf "$WORK"' EXIT
  cat > "$WORK/cs.cnf" <<EOF
[ req ]
distinguished_name = dn
x509_extensions = v3
prompt = no
[ dn ]
CN = $CN
[ v3 ]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
EOF
  openssl req -x509 -newkey rsa:2048 -nodes \
    -keyout "$WORK/cs.key" -out "$WORK/cs.crt" -days 3650 \
    -config "$WORK/cs.cnf" -extensions v3
  # -legacy: OpenSSL 3 defaults to a MAC algorithm Apple's Security framework
  # can't read ("MAC verification failed during PKCS12 import"). Legacy mode
  # uses SHA1/3DES which macOS imports fine. (Harmless on LibreSSL/system.)
  openssl pkcs12 -export -legacy -inkey "$WORK/cs.key" -in "$WORK/cs.crt" \
    -out "$WORK/cs.p12" -passout pass:p12pass -name "$CN"

  echo "==> Creating dedicated keychain and importing identity..."
  security delete-keychain "$KC" 2>/dev/null || true
  security create-keychain -p "$KCPW" "$KC"
  security set-keychain-settings "$KC"        # no auto-lock timeout
  security unlock-keychain -p "$KCPW" "$KC"
  # keep this keychain in the user search list alongside the existing ones
  security list-keychains -d user -s "$KC" \
    $(security list-keychains -d user | sed 's/"//g')
  security import "$WORK/cs.p12" -k "$KC" -P p12pass -T /usr/bin/codesign
  security set-key-partition-list -S apple-tool:,apple: -s -k "$KCPW" "$KC" >/dev/null

  # Trust it for code signing in the user domain so codesign builds a valid
  # chain. (User domain = no sudo; may prompt once for your login password.)
  security add-trusted-cert -r trustRoot -p codeSign \
    -k "$KC" "$WORK/cs.crt" 2>/dev/null || \
    echo "    (trust step skipped/declined — signing may still work)"
fi

# Unlock unconditionally: on re-runs the creation block above is skipped, so the
# keychain may be locked (errSecInternalComponent at sign time otherwise).
security unlock-keychain -p "$KCPW" "$KC"

echo "==> Signing $APP (with $ENT) ..."
codesign --force --deep --options runtime \
  --entitlements "$ENT" \
  --sign "$CN" "$APP"

echo "==> Verifying signature ..."
codesign -dv "$APP" 2>&1 | grep -iE "Authority|Identifier|Signature|TeamIdentifier" || true

echo
echo "Done. Next: reset + re-grant TCC ONCE so the grant binds to this cert:"
echo "  tccutil reset Microphone com.pais.handy"
echo "  tccutil reset Accessibility com.pais.handy"
echo "  tccutil reset ListenEvent com.pais.handy"
echo "  open -a Handy   # then re-grant Microphone + Accessibility + Input Monitoring"
echo
echo "After every future rebuild, just re-sign before using:"
echo "  bash scripts/setup-local-signing.sh"
