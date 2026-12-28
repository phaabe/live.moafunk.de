#!/usr/bin/env bash
# Run on your Mac, not on a server. Creates the missing "Moafunk PRODUCTION_AZURACAST_*"
# items in Bitwarden, in the folder of the staging ones, and pipes the values
# over ssh into azuracast.sh install-env on production. No value is printed,
# written to a file on the Mac or passed as a program argument.
#
#   export BW_SESSION="$(bw unlock --raw)"
#   backend/deploy/push-azuracast-secrets.sh -i ~/.ssh/<key> root@<production>
set -euo pipefail

die() {
  echo "push-azuracast-secrets: $*" >&2
  exit 1
}

[[ $# -ge 1 ]] || die "usage: push-azuracast-secrets.sh [ssh options] <user@production>"
[[ "$(bw status | jq -r .status)" == unlocked ]] || die 'run: export BW_SESSION="$(bw unlock --raw)"'
bw sync >/dev/null

# The one item with exactly this name, "null" when there is none.
item() {
  bw list items --search "$1" | jq -e --arg n "$1" 'map(select(.name==$n))
    | if length > 1 then error("\(length) items named \($n)") else .[0] end | . // "null"'
}

folder="$(item "Moafunk STAGING_AZURACAST_API_KEY" | jq -er '.folderId')" ||
  die "item 'Moafunk STAGING_AZURACAST_API_KEY' not found; is this the right account?"
template="$(bw get template item)"

payload=""
for name in AZURACAST_DB_PASSWORD AZURACAST_ADMIN_PASSWORD AZURACAST_API_KEY; do
  title="Moafunk PRODUCTION_$name"
  found="$(item "$title")"
  if [[ "$found" == '"null"' ]]; then
    user=""
    case "$name" in
      # AzuraCast API keys are <16 hex>:<32 hex>.
      AZURACAST_API_KEY) secret="$(openssl rand -hex 8):$(openssl rand -hex 16)" ;;
      AZURACAST_ADMIN_PASSWORD) user="admin@live.moafunk.de" secret="$(bw generate -uln --length 32)" ;;
      *) secret="$(bw generate -uln --length 48)" ;;
    esac
    printf '%s' "$secret" |
      jq -Rs --arg n "$title" --arg f "$folder" --arg u "$user" --argjson t "$template" \
        '. as $p | $t | .type=1 | .name=$n | .folderId=$f | .notes="live.moafunk.de production (backend/deploy)" | .login={username:$u, password:$p}' |
      bw encode | bw create item >/dev/null
    echo "created Bitwarden item '$title'"
  else
    secret="$(jq -er '.login.password' <<<"$found")" || die "'$title' has no password"
  fi
  payload="$payload$name=$secret"$'\n'
done
unset secret found
bw sync >/dev/null

printf '%s' "$payload" | ssh "$@" /opt/unheard-backend/azuracast/azuracast.sh install-env
