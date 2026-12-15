#!/usr/bin/env bash
# Unit tests for clyops.sh that the shared conformance suite cannot see:
# caller variables, arrays, set -euo pipefail, and the non-exiting parse.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
failures=0

check() { # description expected actual
    if [[ "$2" == "$3" ]]; then echo "ok - $1"; else echo "not ok - $1: expected [$2], got [$3]"; failures=$((failures + 1)); fi
}

# Each scenario runs in a fresh bash so registrations don't leak between them.
run() { bash -c "set -euo pipefail; source '$here/../clyops.sh'; $1" _ "${@:2}" 2>&1; }

check "scalars, flags and arrays land in caller variables" "in.txt|5|true|a b|x y z" "$(run '
    clyops_arg FILE "File"
    clyops_arg_variadic REST "Rest"
    clyops_opt COUNT count n 1 "Count" Options int
    clyops_opt FAST fast f flag "Fast"
    clyops_opt_array TAG tag t "Tags"
    clyops_run "$@"
    echo "$FILE|$COUNT|$FAST|${TAG[*]}|${REST[*]}"' in.txt -fn5 -t a -t b x y z)"

check "variables named like library locals are not shadowed" "1|2|3" "$(run '
    clyops_opt long long "" 1 "x"
    clyops_opt opt opt "" 2 "x"
    clyops_opt i i "" 3 "x"
    clyops_run
    echo "$long|$opt|$i"')"

check "bool rule normalizes to true/false" "false" "$(run '
    clyops_opt ON on "" yes "x" Options bool
    clyops_run --on off
    echo "$ON"')"

check "optional unset option is empty under set -u" "[]" "$(run '
    clyops_opt MAYBE maybe "" optional "x"
    clyops_run
    echo "[$MAYBE]"')"

check "clyops_parse reports errors without exiting" "rc=1 err=Unknown option: --nope" "$(run '
    clyops_opt A a "" 1 "x"
    rc=0; clyops_parse --nope || rc=$?
    echo "rc=$rc err=$_CLYOPS_ERROR"')"

check "clyops_parse flags help" "help=1" "$(run '
    rc=0; clyops_parse -h || rc=$?
    echo "help=$_CLYOPS_HELP"')"

check "environment captured at registration" "7|env" "$(COUNT=7 run '
    clyops_opt COUNT count "" 1 "x" Options int
    clyops_run
    echo "$COUNT|$(clyops_source count)"')"

check "is_set and is_explicitly_set" "yes no yes" "$(COUNT=7 run '
    clyops_opt COUNT count "" 1 "x"
    clyops_opt V v "" flag "x"
    clyops_opt W w "" flag "x"
    clyops_run --v
    a=no b=no c=no
    clyops_is_set v && a=yes
    clyops_is_set count && b=yes
    clyops_is_explicitly_set count && c=yes
    echo "$a $b $c"')"

check "unknown rule is a registration error" "Unknown validation rule 'nope' for --a" "$(run '
    clyops_opt A a "" 1 "x" Options nope' | sed 's/.*\] //')"

check "logging honors CLYOPS_SILENT except die" "[error] boom" "$(CLYOPS_SILENT=true run '
    info hidden; warn hidden; error hidden
    die 3 boom' | sed 's/^[0-9: -]* //')"

check "secret values are masked in values JSON but not in variables" "hunter2|***" "$(run '
    clyops_opt TOKEN token "" "" "Token" Auth "secret:string:3-"
    clyops_run "$@"
    printf "%s|%s\n" "$TOKEN" "$(clyops_values_json | sed -n "s/.*\"TOKEN\": \"\(.*\)\".*/\1/p")"' --token hunter2)"

check "relationships" "Options --a and --b cannot be used together" "$(run '
    clyops_opt A a a flag "A"; clyops_opt B b b flag "B"
    clyops_exclusive a b
    clyops_parse -ab || echo "$_CLYOPS_ERROR"')"

check "unknown effect is a registration error" "Unknown effect 'sideways'" "$(run '
    clyops_effects sideways' | sed 's/.*\] //')"

check "commands set CLYOPS_COMMAND and the chain's variables" "db migrate|3|x|latest" "$(run '
    clyops_opt CONFIG config c optional "Config" Global
    clyops_command db "Database"
    clyops_command "db migrate" "Migrate"
    clyops_opt TO to "" optional "Target" Options int
    clyops_arg NAME "Name" latest
    clyops_run "$@"
    echo "${CLYOPS_COMMAND[*]}|$TO|$CONFIG|$NAME"' db -c x migrate --to 3)"

check "sibling commands may reuse option names" "seed|5" "$(run '
    clyops_command migrate "Migrate"; clyops_opt TO to "" optional "Target" Options int
    clyops_command seed "Seed"; clyops_opt TO to "" 1 "Rows" Options int
    clyops_run "$@"
    echo "${CLYOPS_COMMAND[*]}|$TO"' seed --to 5)"

check "commands and positional arguments do not mix" "Cannot mix commands and positional arguments" "$(run '
    clyops_arg X "X"; clyops_command c "C"' | sed 's/.*\] //')"

check "a strict config prefix must be a config prefix" "Strict config prefix 'x:' is not a config prefix" "$(run '
    clyops_opt C config c optional "C"; clyops_config config "a:"; clyops_config_strict x:' | sed 's/.*\] //')"

check "optionEnv names an option" "Unknown option --b for optionEnv" "$(run '
    clyops_opt A a "" flag "A"; clyops_option_env b ""' | sed 's/.*\] //')"

check "optionEnv: a command's option reads the named variable" "7|" "$(LIMIT=9 OTHER=7 NOTE=x run '
    clyops_command go "Go"
    clyops_opt LIMIT limit "" optional "Limit"
    clyops_opt NOTE note "" optional "Note"
    clyops_option_env limit OTHER
    clyops_option_env note ""
    clyops_run go
    echo "$LIMIT|$NOTE"')"

check "role registration errors" "Invalid role name '7up'|Invalid role name 'a:b'|Unknown role direction 'both'|Duplicate role 'log'" "$(
    for reg in 'clyops_role 7up out X' 'clyops_role a:b out X' 'clyops_role log both X' \
        'clyops_role log out X; clyops_role log in Y'; do
        run "$reg" | sed 's/.*\] //'
    done | paste -sd'|' -)"

check "emit and forward_fds follow the CLYOPS_FDS mapping" '{"pct":50}|plain|ends|progress:7,log:7|unset' "$(
    tmp="$(mktemp)"; trap 'rm -f "$tmp"' RETURN
    { CLYOPS_FDS="progress:7, extra:9, log:7" run '
        clyops_role progress out "Progress"; clyops_role extra in "Extra"
        clyops_run
        clyops_emit progress "{\"pct\":50}"; clyops_emit progress plain; clyops_emit progress $'"'"'ends\n'"'"'
        clyops_fd_open extra >&2 || true; clyops_fd_open log >&2 || true
        clyops_forward_fds progress extra log nope >&8
        echo "${CLYOPS_FDS-unset}" >&8' 7>"$tmp" 8>>"$tmp" >/dev/null; } 2>&1
    paste -sd'|' "$tmp"
    )"

check "emit to an undeclared role or an input is a programming error" "Unknown role 'nope'|Role 'extra' is not an output" "$({
    run 'clyops_role extra in X; clyops_run; clyops_emit nope x' | sed 's/.*\] //'
    run 'clyops_role extra in X; clyops_run; clyops_emit extra x' | sed 's/.*\] //'; } | paste -sd'|' -)"

check "malformed CLYOPS_FDS entries warn" "Ignoring CLYOPS_FDS entry 'meta'|Ignoring CLYOPS_FDS entry 'progress:1'" "$(
    CLYOPS_FDS="meta, progress:1" run 'clyops_role progress out P; clyops_run' | sed 's/.*\] //' | paste -sd'|' -)"

check "roles: commands inherit, help lists their own" "2||2|Output [plan]: Migration plan|0" "$({ CLYOPS_FDS=progress:2,plan:2 run '
    clyops_role progress out "Progress"
    clyops_command db "Database"; clyops_command "db migrate" "Migrate"; clyops_role plan out "Migration plan"
    clyops_command "db status" "Status"
    clyops_run "$@"
    clyops_fd_open progress; clyops_fd_open plan || echo' db status
    CLYOPS_FDS=progress:2,plan:2 run '
    clyops_role progress out "Progress"
    clyops_command db "Database"; clyops_command "db migrate" "Migrate"; clyops_role plan out "Migration plan"
    clyops_run "$@"; clyops_fd_open plan
    clyops_usage | grep "\[plan\]"; clyops_usage | grep -c "\[progress\]" || true' db migrate; } | paste -sd'|' -)"

check "complete: dynamic values, sanitized, from the words typed" "opt	--count	-	value	choice	a,b,w:-x	Count|arg	FILE	single	file	-	File" "$(run '
    list() { printf "%s\n" a "b c" "" "x,y" a b; for w in "$@"; do echo "w:$w"; done; }
    broken() { echo partial; return 3; }
    clyops_arg FILE "File" "" path
    clyops_opt COUNT count "" 1 "Count" Options int
    clyops_complete count list
    clyops_complete FILE broken
    clyops_completion_data -x | grep -E "^(opt	--count|arg)"' | paste -sd'|' -)"

check "complete: commands pass the words after them, schema marks dynamic" "arg	target	single	choice	w:-n	Target|true|false|false" "$({ run '
    t() { for w in "$@"; do echo "w:$w"; done; }
    clyops_command db "Database"
    clyops_arg target "Target"
    clyops_opt NAME name "" optional "Name"
    clyops_complete target t
    clyops_run "$@"' --bash-completion -- db -n | grep ^arg
    run 'clyops_arg target "Target"; clyops_opt NAME name "" optional "Name"; clyops_complete target t; clyops_run --help-json-schema' | grep '"dynamic"' | sed 's/.*: //'; } | paste -sd'|' -)"

check "complete: the completer doesn't run when parsing" "x" "$(run '
    t() { echo RAN >&2; }
    clyops_opt NAME name "" optional "Name"
    clyops_complete name t
    clyops_run --name x; echo "$NAME"')"

check "complete: unknown names and flags are programming errors" "Unknown option or argument 'nope' for complete|Flag --fast takes no value to complete" "$({
    run 'clyops_complete nope f' | sed 's/.*\] //'
    run 'clyops_opt FAST fast f flag F; clyops_complete fast f' | sed 's/.*\] //'; } | paste -sd'|' -)"

check "complete: --complete-values pages for the completer, keeping spaces" '{"values":["alpha","a b"],"more":true}|{"values":["albert"],"more":false}' "$({ run '
    list() { printf "%s\n" alpha beta "a b" albert alpha; }
    clyops_opt NAME name "" optional "Name"
    clyops_complete name list
    clyops_run --complete-values name a 2 0'
    run 'list() { printf "%s\n" alpha beta "a b" albert; }; clyops_opt NAME name "" optional "Name"; clyops_complete name list; clyops_run --complete-values name al 5 1'; } | paste -sd'|' -)"

check "complete: a paged completer gets the request" '{"values":["x:q:3:4:-n"],"more":false}' "$(run '
    list() { echo "x:$CLYOPS_COMPLETE_PREFIX:$CLYOPS_COMPLETE_LIMIT:$CLYOPS_COMPLETE_OFFSET:$*"; }
    clyops_opt NAME name "" optional "Name"
    clyops_complete name list paged
    clyops_run --complete-values name q 2 4 -- -n')"

check "complete: registering again replaces the completer" '{"values":["two"],"more":false}' "$(run '
    a() { echo one; }; b() { echo two; }
    clyops_opt NAME name "" optional "Name"
    clyops_complete name a paged
    clyops_complete name b
    clyops_run --complete-values name "" 5 0')"

check "complete: --complete-values errors" "No completer for 'nope'|Completer for 'name' failed|LIMIT and OFFSET must be integers (LIMIT >= 1)" "$({
    run 'clyops_opt NAME name "" optional "Name"; clyops_run --complete-values nope "" 5 0' | sed 's/.*\] //'
    run 'f() { return 1; }; clyops_opt NAME name "" optional "Name"; clyops_complete name f; clyops_run --complete-values name "" 5 0' | sed 's/.*\] //'
    run 'clyops_opt NAME name "" optional "Name"; clyops_run --complete-values name "" 0 0' | sed 's/.*\] //'; } | paste -sd'|' -)"

# The clyops_config_* wrappers, against a stub tool and (when built) the real one.
stub="$(mktemp -d)"
trap 'rm -rf "$stub"' EXIT
cat > "$stub/tool" <<'STUB'
#!/usr/bin/env bash
case "$*" in
    "argv f p: --tool t") [[ "${CLYOPS_SILENT:-}" == true ]] || printf 'note\n' >&2; printf '%s\0' --name 'a b' $'two\nlines' ;;
    "argv f p: --tool t --env") printf '%s\0' TOKEN=s3 ;;
    "argv bad p: --tool t") echo "boom" >&2; exit 1 ;;
    *) echo "called: $*" ;;
esac
STUB
chmod +x "$stub/tool"

check "config: argv fills the words and env arrays" "3|--name|a b|two/lines|TOKEN=s3" "$(CLYOPS_CONFIG_BIN="$stub/tool" run '
    clyops_config_argv W E f p: --tool t
    w2="${W[2]}"
    echo "${#W[@]}|${W[0]}|${W[1]}|${w2//$'"'"'\n'"'"'//}|${E[*]}"')"

check "config: argv failure returns 1 and empties the arrays" "rc=1 0 0" "$(CLYOPS_CONFIG_BIN="$stub/tool" run '
    W=(x); E=(y); rc=0
    clyops_config_argv W E bad p: --tool t 2>/dev/null || rc=$?
    echo "rc=$rc ${#W[@]} ${#E[@]}"')"

check "config: the other wrappers pass their arguments through" "called: set f a:x=1|called: resolve f a: --json" "$(CLYOPS_CONFIG_BIN="$stub/tool" run '
    clyops_config_set f a:x=1; clyops_config_resolve f a: --json' | paste -sd'|' -)"

check "config: a missing tool is an error" "clyops-config not found: install it or set CLYOPS_CONFIG_BIN|rc=1" "$(CLYOPS_CONFIG_BIN="$stub/none" run '
    rc=0; clyops_config_resolve f 2>&1 || rc=$?; echo "rc=$rc"' | sed 's/.*\] //' | paste -sd'|' -)"

real="$here/../../../apps/config/target/debug/clyops-config"
if [[ -x "$real" ]]; then
    printf 'a:x=1\n@include? missing.cfg\na:secret=hunter2\na:x=two words\n' > "$stub/run.cfg"
    printf '{"name":"p","options":[{"name":"x","type":"string"},{"name":"secret","type":"string","secret":true,"env":"P_SECRET"}]}' > "$stub/schema.json"
    check "config: argv with the real clyops-config" "--x|two words|P_SECRET=hunter2" "$(CLYOPS_CONFIG_BIN="$real" run '
        clyops_config_argv W E "$1" a: --schema "$2"
        echo "${W[0]}|${W[1]}|${E[*]}"' "$stub/run.cfg" "$stub/schema.json")"
else
    echo "skip - clyops-config is not built (apps/config)"
fi

if (( failures )); then echo "$failures failed"; exit 1; fi
echo "all passed"
