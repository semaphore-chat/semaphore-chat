#!/usr/bin/env bash
# Switches each rule of the list off, one at a time, and says what noticed it. A run or the walk
# over every order has to fail; for the rules marked `case` a test of one case does.
#
#   native/scripts/in-image.sh crates/semaphore-e2ee/scripts/rules-switches.sh
#
# SWITCH_RUNS: the most seeds of each kind a switch gets (100,000). The runs stop at the first
# failure. Exits 1 if a switch went unnoticed.
set -uo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../../.." || exit 2

build="$(cargo test --release --locked -p semaphore-e2ee --lib --no-run 2>&1)" || {
  echo "$build"
  exit 2
}
bin="$(printf '%s\n' "$build" | sed -n 's/.*Executable .*(\(.*semaphore_e2ee-[0-9a-f]*\))$/\1/p')"
[ -x "$bin" ] || {
  echo "no test binary in: $build"
  exit 2
}
cd crates/semaphore-e2ee || exit 2

missed=0
row() { printf '| %-28s | %-34s | %s\n' "$@"; }
row switch "noticed by" "first seed, what it said"

# <name> for runs and every order; <name> case for a test of one case.
while read -r name kind; do
  by=""
  said=""
  if [ "$kind" = case ]; then
    out="$(E2EE_SWITCH="$name" timeout 600 "$bin" rules::tests::cases::every_shared_case rules::tests::saving 2>&1)"
    if [ $? = 101 ]; then
      by="case"
      said="$(printf '%s\n' "$out" | grep -m1 -oE '^[0-9]+ differences')"
      said="${said:-a test of saving}"
    fi
  else
    out="$(E2EE_SWITCH="$name" E2EE_RUNS="${SWITCH_RUNS:-100000}" timeout 600 \
      "$bin" rules::tests::runs --nocapture 2>&1)"
    if [ $? = 101 ] && printf '%s\n' "$out" | grep -q '^BAD:'; then
      by="runs"
      said="$(printf '%s\n' "$out" | grep -m1 '^BAD:' |
        sed 's/^BAD: \(.*\) ([0-9]* runs, first seed \([0-9]*\), lie \(.*\))$/\2 (lie \3): \1/' |
        cut -c1-90)"
    fi
    out="$(E2EE_SWITCH="$name" timeout 600 "$bin" rules::tests::every_order --nocapture 2>&1)"
    if [ $? = 101 ] && printf '%s\n' "$out" | grep -q 'BAD:'; then
      by="${by:+$by, }every order"
    fi
  fi
  [ -n "$by" ] || {
    by="NOT NOTICED"
    missed=1
  }
  row "$name" "$by" "$said"
done <<'SWITCHES'
off_only_while_listed run
waiting_asks_again run
both_heads run
header_ends_let_go run
note_against_gone_by run
fork_ends_let_go run
on_ends_let_go run
rest_encrypts run
tap_carries_record run
send_carries_seen run
removal_remembered run
removal_over_fork case
waiting_takes_no_removal case
removal_judged_once case
let_in_by_removed run
hold_while_turning_on run
written_encrypted run
started_over_holds run
claim_holds run
claim_on_newest case
offered_holds run
only_this_devices_turn run
hand_back_only_listed run
waiting_follows_server run
start_over_survives run
starting_list_wins case
tasks_keep_place run
new_on_after_signer_unknown run
key_limits case
limits case
saves_number case
all_claims_kept run
claims_over_holds case
removed_keys_stay_out case
later_generation_stays_claimed case
known_head_claimed run
contradiction_once case
friends_word_does_not_stop run
record_before_end run
contradiction_by_anyone run
turn_on_always_kept run
no_takes_back run
removed_by_removing_stops run
note_keeps_unknown_chats run
button_carries_screen run
start_list_goes run
refused_encrypts run
bad_seals_cleared case
sign_out_keep_is_not_kept run
turn_on_done_is_on case
branch_is_doubt run
button_ends_stop case
clock_wrong case
contradiction_is_doubt run
finishing_setup case
fork_removal_signer run
friends_word_is_doubt run
heads_only_from_active case
later_device_names_heads case
new_list_has_line run
older_named_has_line run
own_branch_is_doubt run
own_contradiction_is_doubt run
removal_kept_by_generation run
removed_by_removing_is_doubt case
removing_of_its_generation case
start_over_once case
starting_ends_on_own_list run
stopped_stays_stopped run
finishing_while_waiting case
cut_note_holds case
note_carries_left_out case
note_waits_for_own case
waiting_notes_written case
note_owed_told case
recovery_leaves_unknown case
waiting_is_remembered case
keys_remember_awaited case
keys_keep_left_out case
unnamed_chat_counted case
unstarted_with_list_holds case
off_record_keeps_hold case
stale_while_turning_on case
contact_is_kept case
note_in_order_of_contact case
other_person_stops case
no_is_remembered case
refused_is_removed case
refused_kept_until_signed case
yes_ends_refusal case
removal_ends_refusal case
start_over_ends_refusal case
others_start_keeps_refusal case
canceled_start_keeps_doubt run
refused_oldest_goes case
no_never_for_itself case
refusal_removes_apps_only case
no_note_while_removing case
no_note_while_refused case
opened_seal_wins case
uncounted_key_is_asked_for case
SWITCHES
exit "$missed"
