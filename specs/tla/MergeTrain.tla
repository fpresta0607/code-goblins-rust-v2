------------------------------ MODULE MergeTrain ------------------------------
EXTENDS Integers, FiniteSets

CONSTANTS Tasks, CriticalTasks, MaxPushes, MaxLandings

ASSUME CriticalTasks \subseteq Tasks

States == {"idle", "queued", "committing", "updating", "verifying", "shipping",
           "merging", "calling", "requested", "uncertain", "awaiting_owner",
           "landed", "failed", "removed"}
Active == {"committing", "updating", "verifying", "shipping", "merging",
           "calling", "requested", "uncertain"}
Removable == {"queued", "verifying", "requested", "uncertain", "awaiting_owner"}
Due == {"committing", "updating", "verifying", "shipping", "merging", "requested"}
Ended == {"idle", "landed", "failed", "removed"}
MaxTip == Cardinality(Tasks) + MaxPushes
MaxRound == MaxTip + 1
None == -1

VARIABLES
    state, position, nextPosition, landings,
    committed, contains, round, verified,
    tip, pushes, held, approved,
    mergeCalls, mergeLog

vars == <<state, position, nextPosition, landings, committed, contains, round,
          verified, tip, pushes, held, approved, mergeCalls, mergeLog>>

MergeFacts == [task : Tasks, held : BOOLEAN, current : BOOLEAN,
               verified : BOOLEAN, approved : BOOLEAN, reported : BOOLEAN]

TypeOK ==
    /\ state \in [Tasks -> States]
    /\ position \in [Tasks -> 0..(Cardinality(Tasks) * MaxLandings)]
    /\ nextPosition \in 1..(Cardinality(Tasks) * MaxLandings + 1)
    /\ landings \in [Tasks -> 0..MaxLandings]
    /\ committed \in [Tasks -> BOOLEAN]
    /\ contains \in [Tasks -> 0..MaxTip]
    /\ round \in [Tasks -> 0..MaxRound]
    /\ verified \in [Tasks -> {None} \cup (0..MaxTip)]
    /\ tip \in 0..MaxTip
    /\ pushes \in 0..MaxPushes
    /\ held \in BOOLEAN
    /\ approved \in [Tasks -> {None} \cup (0..MaxRound)]
    /\ mergeCalls \in [Tasks -> 0..2]
    /\ mergeLog \subseteq MergeFacts

Init ==
    /\ state = [t \in Tasks |-> "idle"]
    /\ position = [t \in Tasks |-> 0]
    /\ nextPosition = 1
    /\ landings = [t \in Tasks |-> 0]
    /\ committed = [t \in Tasks |-> FALSE]
    /\ contains = [t \in Tasks |-> 0]
    /\ round = [t \in Tasks |-> 0]
    /\ verified = [t \in Tasks |-> None]
    /\ tip = 0
    /\ pushes = 0
    /\ held = FALSE
    /\ approved = [t \in Tasks |-> None]
    /\ mergeCalls = [t \in Tasks |-> 0]
    /\ mergeLog = {}

Set(t, s) == state' = [state EXCEPT ![t] = s]

NoneActive == \A t \in Tasks : state[t] \notin Active

Land(t) ==
    /\ state[t] \in {"idle", "failed", "removed"}
    /\ mergeCalls[t] = 0
    /\ landings[t] < MaxLandings
    /\ Set(t, "queued")
    /\ position' = [position EXCEPT ![t] = nextPosition]
    /\ nextPosition' = nextPosition + 1
    /\ landings' = [landings EXCEPT ![t] = @ + 1]
    /\ UNCHANGED <<committed, contains, round, verified, tip, pushes, held,
                   approved, mergeCalls, mergeLog>>

Start(t) ==
    /\ state[t] = "queued"
    /\ NoneActive
    /\ \A u \in Tasks : state[u] = "queued" => position[t] <= position[u]
    /\ Set(t, IF committed[t] THEN "updating" ELSE "committing")
    /\ UNCHANGED <<position, nextPosition, landings, committed, contains, round,
                   verified, tip, pushes, held, approved, mergeCalls, mergeLog>>

Commit(t) ==
    /\ state[t] = "committing"
    /\ Set(t, "updating")
    /\ committed' = [committed EXCEPT ![t] = TRUE]
    /\ UNCHANGED <<position, nextPosition, landings, contains, round, verified,
                   tip, pushes, held, approved, mergeCalls, mergeLog>>

Current(t) ==
    /\ state[t] = "updating"
    /\ contains[t] = tip
    /\ Set(t, IF verified[t] = contains[t] THEN "shipping" ELSE "verifying")
    /\ UNCHANGED <<position, nextPosition, landings, committed, contains, round,
                   verified, tip, pushes, held, approved, mergeCalls, mergeLog>>

Updated(t) ==
    /\ state[t] = "updating"
    /\ contains[t] # tip
    /\ Set(t, "verifying")
    /\ contains' = [contains EXCEPT ![t] = tip]
    /\ round' = [round EXCEPT ![t] = @ + 1]
    /\ verified' = [verified EXCEPT ![t] = None]
    /\ UNCHANGED <<position, nextPosition, landings, committed, tip, pushes,
                   held, approved, mergeCalls, mergeLog>>

Conflicted(t) ==
    /\ state[t] = "updating"
    /\ contains[t] # tip
    /\ Set(t, "failed")
    /\ UNCHANGED <<position, nextPosition, landings, committed, contains, round,
                   verified, tip, pushes, held, approved, mergeCalls, mergeLog>>

Verified(t) ==
    /\ state[t] = "verifying"
    /\ Set(t, "shipping")
    /\ verified' = [verified EXCEPT ![t] = contains[t]]
    /\ UNCHANGED <<position, nextPosition, landings, committed, contains, round,
                   tip, pushes, held, approved, mergeCalls, mergeLog>>

GateFailed(t) ==
    /\ state[t] = "verifying"
    /\ Set(t, "failed")
    /\ UNCHANGED <<position, nextPosition, landings, committed, contains, round,
                   verified, tip, pushes, held, approved, mergeCalls, mergeLog>>

Shipped(t) ==
    /\ state[t] = "shipping"
    /\ Set(t, "merging")
    /\ UNCHANGED <<position, nextPosition, landings, committed, contains, round,
                   verified, tip, pushes, held, approved, mergeCalls, mergeLog>>

TipMoved(t) ==
    /\ state[t] = "merging"
    /\ ~held
    /\ contains[t] # tip
    /\ Set(t, "updating")
    /\ UNCHANGED <<position, nextPosition, landings, committed, contains, round,
                   verified, tip, pushes, held, approved, mergeCalls, mergeLog>>

NeedsOwner(t) ==
    /\ state[t] = "merging"
    /\ ~held
    /\ contains[t] = tip
    /\ t \in CriticalTasks
    /\ approved[t] # round[t]
    /\ Set(t, "awaiting_owner")
    /\ UNCHANGED <<position, nextPosition, landings, committed, contains, round,
                   verified, tip, pushes, held, approved, mergeCalls, mergeLog>>

Facts(t) ==
    [task |-> t, held |-> held, current |-> contains[t] = tip,
     verified |-> verified[t] = contains[t],
     approved |-> t \notin CriticalTasks \/ approved[t] = round[t],
     reported |-> contains[t] # tip]

MayMerge(t) ==
    /\ state[t] = "merging"
    /\ ~held
    /\ contains[t] = tip
    /\ (t \notin CriticalTasks \/ approved[t] = round[t])

Checked(t) ==
    /\ MayMerge(t)
    /\ Set(t, "calling")
    /\ UNCHANGED <<position, nextPosition, landings, committed, contains, round,
                   verified, tip, pushes, held, approved, mergeCalls, mergeLog>>

MergeCall(t, outcome) ==
    /\ state[t] = "calling"
    /\ ~held
    /\ (t \notin CriticalTasks \/ approved[t] = round[t])
    /\ mergeCalls' = [mergeCalls EXCEPT ![t] = @ + 1]
    /\ mergeLog' = mergeLog \cup {Facts(t)}
    /\ Set(t, outcome)
    /\ tip' = IF outcome = "landed" THEN tip + 1 ELSE tip
    /\ UNCHANGED <<position, nextPosition, landings, committed, contains, round,
                   verified, pushes, held, approved>>

Merge(t) ==
    \/ MergeCall(t, "landed")
    \/ MergeCall(t, "requested")
    \/ MergeCall(t, "uncertain")

QueueMerged(t) ==
    /\ state[t] = "requested"
    /\ Set(t, "landed")
    /\ tip' = tip + 1
    /\ UNCHANGED <<position, nextPosition, landings, committed, contains, round,
                   verified, pushes, held, approved, mergeCalls, mergeLog>>

QueueDropped(t) ==
    /\ state[t] = "requested"
    /\ Set(t, "failed")
    /\ UNCHANGED <<position, nextPosition, landings, committed, contains, round,
                   verified, tip, pushes, held, approved, mergeCalls, mergeLog>>

Unconfirmed(t) ==
    /\ state[t] \in Due
    /\ Set(t, "uncertain")
    /\ UNCHANGED <<position, nextPosition, landings, committed, contains, round,
                   verified, tip, pushes, held, approved, mergeCalls, mergeLog>>

Approve(t) ==
    /\ approved[t] # round[t]
    /\ approved' = [approved EXCEPT ![t] = round[t]]
    /\ UNCHANGED <<state, position, nextPosition, landings, committed, contains,
                   round, verified, tip, pushes, held, mergeCalls, mergeLog>>

Reenter(t) ==
    /\ state[t] = "awaiting_owner"
    /\ approved[t] = round[t]
    /\ Set(t, "queued")
    /\ UNCHANGED <<position, nextPosition, landings, committed, contains, round,
                   verified, tip, pushes, held, approved, mergeCalls, mergeLog>>

Remove(t) ==
    /\ state[t] \in Removable
    /\ Set(t, "removed")
    /\ UNCHANGED <<position, nextPosition, landings, committed, contains, round,
                   verified, tip, pushes, held, approved, mergeCalls, mergeLog>>

Hold ==
    /\ held' = ~held
    /\ UNCHANGED <<state, position, nextPosition, landings, committed, contains,
                   round, verified, tip, pushes, approved, mergeCalls, mergeLog>>

Push ==
    /\ pushes < MaxPushes
    /\ tip' = tip + 1
    /\ pushes' = pushes + 1
    /\ UNCHANGED <<state, position, nextPosition, landings, committed, contains,
                   round, verified, held, approved, mergeCalls, mergeLog>>

Next ==
    \/ Hold
    \/ Push
    \/ \E t \in Tasks :
        \/ Land(t) \/ Start(t) \/ Commit(t)
        \/ Current(t) \/ Updated(t) \/ Conflicted(t)
        \/ Verified(t) \/ GateFailed(t) \/ Shipped(t)
        \/ TipMoved(t) \/ NeedsOwner(t) \/ Checked(t) \/ Merge(t)
        \/ QueueMerged(t) \/ QueueDropped(t) \/ Unconfirmed(t)
        \/ Approve(t) \/ Reenter(t) \/ Remove(t)

Spec == Init /\ [][Next]_vars

OneActiveEntry == Cardinality({t \in Tasks : state[t] \in Active}) <= 1

NoMergeWhileHeld == \A fact \in mergeLog : ~fact.held

NoMergeUnverifiedOrOnAnUnreportedBase ==
    \A fact \in mergeLog : fact.verified /\ (fact.current \/ fact.reported)

NoCriticalMergeWithoutItsDecision ==
    \A fact \in mergeLog : fact.task \in CriticalTasks => fact.approved

NoUncertainMergeRepeated == \A t \in Tasks : mergeCalls[t] <= 1

=============================================================================
