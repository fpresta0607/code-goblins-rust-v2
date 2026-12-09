----------------------------- MODULE AgentUpdate -----------------------------
EXTENDS Naturals

CONSTANTS Chats, WorkingVersion, NewerVersion, NoVersion, MaxRestarts

Versions == {WorkingVersion, NewerVersion}
ProbeOutcomes == {"passed", "failed", "refused_for_sign_in"}
Findings == {"not_probed"} \cup ProbeOutcomes
InstallStates == {"absent", "installing", "installed", "failed"}
TurnStates == {"idle", "queued", "launching", "running", "uncertain"}
ActiveTurnStates == {"queued", "launching", "running", "uncertain"}
AgentStates == {"ready", "needs_sign_in", "failed"}
OperationStates == {"none", "running", "succeeded", "uncertain"}
NoPendingUpdate == [version |-> NoVersion, finding |-> "not_probed"]
PendingUpdates ==
    {NoPendingUpdate} \cup [version : {NewerVersion}, finding : {"passed", "refused_for_sign_in"}]
Steps == {"idle", "install", "fetch", "probe", "record_probe", "switch", "record_switch",
          "finish", "sign_in", "record_sign_in"}

VARIABLES
    install, finding,
    catalog, status, pendingUpdate,
    turn, chatVersion,
    pc, operation, probeResult, restarts,
    switchedDuringTurn

installs == <<install, finding>>
agent == <<catalog, status, pendingUpdate>>
turns == <<turn, chatVersion>>
controller == <<pc, operation, probeResult, restarts>>
vars == <<installs, agent, turns, controller, switchedDuringTurn>>

TypeOK ==
    /\ install \in [Versions -> InstallStates]
    /\ finding \in [Versions -> Findings]
    /\ catalog \in Versions
    /\ status \in [version : Versions, state : AgentStates, previous : Versions \cup {NoVersion}]
    /\ pendingUpdate \in PendingUpdates
    /\ turn \in [Chats -> TurnStates]
    /\ chatVersion \in [Chats -> Versions \cup {NoVersion}]
    /\ pc \in Steps
    /\ operation \in OperationStates
    /\ probeResult \in Findings
    /\ restarts \in 0..MaxRestarts
    /\ switchedDuringTurn \in BOOLEAN

Init ==
    /\ install = [v \in Versions |-> IF v = WorkingVersion THEN "installed" ELSE "absent"]
    /\ finding = [v \in Versions |-> IF v = WorkingVersion THEN "passed" ELSE "not_probed"]
    /\ catalog = WorkingVersion
    /\ status = [version |-> WorkingVersion, state |-> "ready", previous |-> NoVersion]
    /\ pendingUpdate = NoPendingUpdate
    /\ turn = [ch \in Chats |-> "idle"]
    /\ chatVersion = [ch \in Chats |-> NoVersion]
    /\ pc = "idle"
    /\ operation = "none"
    /\ probeResult = "not_probed"
    /\ restarts = 0
    /\ switchedDuringTurn = FALSE

AgentStateAfter(outcome) ==
    CASE outcome = "passed" -> "ready"
      [] outcome = "refused_for_sign_in" -> "needs_sign_in"
      [] outcome \in {"failed", "not_probed"} -> "failed"

ATurnIsActive == \E ch \in Chats : turn[ch] \in ActiveTurnStates

AgentIsQuiet == ~ATurnIsActive

Update ==
    /\ pc = "idle"
    /\ operation # "running"
    /\ catalog = WorkingVersion
    /\ pendingUpdate = NoPendingUpdate
    /\ operation' = "running"
    /\ pc' = "install"
    /\ UNCHANGED <<installs, agent, turns, probeResult, restarts, switchedDuringTurn>>

InstallVersion ==
    /\ pc = "install"
    /\ IF install[NewerVersion] = "installed"
       THEN /\ pc' = "probe"
            /\ UNCHANGED install
       ELSE /\ install' = [install EXCEPT ![NewerVersion] = "installing"]
            /\ pc' = "fetch"
    /\ UNCHANGED <<finding, agent, turns, operation, probeResult, restarts, switchedDuringTurn>>

FetchSucceeds ==
    /\ pc = "fetch"
    /\ install' = [install EXCEPT ![NewerVersion] = "installed"]
    /\ pc' = "probe"
    /\ UNCHANGED <<finding, agent, turns, operation, probeResult, restarts, switchedDuringTurn>>

FetchFails ==
    /\ pc = "fetch"
    /\ install' = [install EXCEPT ![NewerVersion] = "failed"]
    /\ pc' = "finish"
    /\ UNCHANGED <<finding, agent, turns, operation, probeResult, restarts, switchedDuringTurn>>

KeepProbe ==
    /\ pc = "probe"
    /\ \E outcome \in ProbeOutcomes :
        /\ finding' = [finding EXCEPT ![NewerVersion] = outcome]
        /\ probeResult' = outcome
    /\ pc' = "record_probe"
    /\ UNCHANGED <<install, agent, turns, operation, restarts, switchedDuringTurn>>

RecordProbeOutcome ==
    /\ pc = "record_probe"
    /\ IF probeResult = "failed"
       THEN /\ pc' = "finish"
            /\ UNCHANGED pendingUpdate
       ELSE /\ pendingUpdate' = [version |-> NewerVersion, finding |-> probeResult]
            /\ pc' = "switch"
    /\ UNCHANGED <<installs, catalog, status, turns, operation, probeResult, restarts,
                   switchedDuringTurn>>

SwitchWhenQuiet ==
    /\ pc = "switch"
    /\ IF pendingUpdate.finding = "passed" /\ AgentIsQuiet
       THEN /\ catalog' = pendingUpdate.version
            /\ pc' = "record_switch"
       ELSE /\ pc' = "finish"
            /\ UNCHANGED catalog
    /\ switchedDuringTurn' = (switchedDuringTurn \/ (catalog' # catalog /\ ATurnIsActive))
    /\ UNCHANGED <<installs, status, pendingUpdate, turns, operation, probeResult, restarts>>

RecordSwitch ==
    /\ pc = "record_switch"
    /\ status' = [version |-> pendingUpdate.version,
                  state |-> AgentStateAfter(pendingUpdate.finding),
                  previous |-> status.version]
    /\ pendingUpdate' = NoPendingUpdate
    /\ pc' = "finish"
    /\ UNCHANGED <<installs, catalog, turns, operation, probeResult, restarts, switchedDuringTurn>>

FinishOperation ==
    /\ pc = "finish"
    /\ operation' = IF operation = "running" THEN "succeeded" ELSE operation
    /\ pc' = "idle"
    /\ UNCHANGED <<installs, agent, turns, probeResult, restarts, switchedDuringTurn>>

FinishUpdates ==
    /\ pc = "idle"
    /\ pendingUpdate # NoPendingUpdate
    /\ pc' = "switch"
    /\ UNCHANGED <<installs, agent, turns, operation, probeResult, restarts, switchedDuringTurn>>

SignInNewerVersion ==
    /\ pc = "idle"
    /\ pendingUpdate.finding = "refused_for_sign_in"
    /\ pc' = "sign_in"
    /\ UNCHANGED <<installs, agent, turns, operation, probeResult, restarts, switchedDuringTurn>>

KeepSignInProbe ==
    /\ pc = "sign_in"
    /\ \E outcome \in ProbeOutcomes :
        /\ finding' = [finding EXCEPT ![NewerVersion] = outcome]
        /\ probeResult' = outcome
    /\ pc' = "record_sign_in"
    /\ UNCHANGED <<install, agent, turns, operation, restarts, switchedDuringTurn>>

RecordSignIn ==
    /\ pc = "record_sign_in"
    /\ pendingUpdate' = IF probeResult = "failed" THEN NoPendingUpdate
                        ELSE [pendingUpdate EXCEPT !.finding = probeResult]
    /\ pc' = "idle"
    /\ UNCHANGED <<installs, catalog, status, turns, operation, probeResult, restarts,
                   switchedDuringTurn>>

EngineRestarts ==
    /\ restarts < MaxRestarts
    /\ restarts' = restarts + 1
    /\ pc' = "idle"
    /\ operation' = IF operation = "running" THEN "uncertain" ELSE operation
    /\ install' = [v \in Versions |-> IF install[v] = "installing" THEN "failed" ELSE install[v]]
    /\ turn' = [ch \in Chats |-> IF turn[ch] = "launching" THEN "uncertain" ELSE turn[ch]]
    /\ probeResult' = "not_probed"
    /\ UNCHANGED <<finding, agent, chatVersion, switchedDuringTurn>>

StartTurn(ch) ==
    /\ turn[ch] = "idle"
    /\ chatVersion[ch] # NoVersion \/ status.state = "ready"
    /\ turn' = [turn EXCEPT ![ch] = "queued"]
    /\ chatVersion' = [chatVersion EXCEPT ![ch] = IF @ = NoVersion THEN catalog ELSE @]
    /\ UNCHANGED <<installs, agent, controller, switchedDuringTurn>>

ClaimLaunch(ch) ==
    /\ turn[ch] = "queued"
    /\ turn' = [turn EXCEPT ![ch] = "launching"]
    /\ UNCHANGED <<installs, agent, chatVersion, controller, switchedDuringTurn>>

HerdrRun(ch) ==
    /\ turn[ch] = "launching"
    /\ turn' = [turn EXCEPT ![ch] = "running"]
    /\ UNCHANGED <<installs, agent, chatVersion, controller, switchedDuringTurn>>

TurnEnds(ch) ==
    /\ turn[ch] = "running"
    /\ turn' = [turn EXCEPT ![ch] = "idle"]
    /\ UNCHANGED <<installs, agent, chatVersion, controller, switchedDuringTurn>>

TurnEndsWithoutReceipt(ch) ==
    /\ turn[ch] = "running"
    /\ turn' = [turn EXCEPT ![ch] = "uncertain"]
    /\ UNCHANGED <<installs, agent, chatVersion, controller, switchedDuringTurn>>

OwnerReconcilesTurn(ch) ==
    /\ turn[ch] = "uncertain"
    /\ turn' = [turn EXCEPT ![ch] = "idle"]
    /\ UNCHANGED <<installs, agent, chatVersion, controller, switchedDuringTurn>>

UpdateStep ==
    \/ Update
    \/ InstallVersion
    \/ FetchSucceeds
    \/ FetchFails
    \/ KeepProbe
    \/ RecordProbeOutcome
    \/ SwitchWhenQuiet
    \/ RecordSwitch
    \/ FinishOperation
    \/ FinishUpdates
    \/ SignInNewerVersion
    \/ KeepSignInProbe
    \/ RecordSignIn

TurnStep ==
    \E ch \in Chats :
        \/ StartTurn(ch)
        \/ ClaimLaunch(ch)
        \/ HerdrRun(ch)
        \/ TurnEnds(ch)
        \/ TurnEndsWithoutReceipt(ch)
        \/ OwnerReconcilesTurn(ch)

Next == UpdateStep \/ TurnStep \/ EngineRestarts

Spec == Init /\ [][Next]_vars

CatalogRunsAVersionThatPassed == finding[catalog] = "passed"

NoSwitchWhileATurnIsActive == ~switchedDuringTurn

WorkingVersionKeptWhileNewerAwaitsSignIn ==
    /\ pendingUpdate.finding = "refused_for_sign_in" => catalog = WorkingVersion
    /\ status.previous # NoVersion => status.state = "ready"

AfterRestartCatalogRunsAVersionThatPassed ==
    restarts > 0 /\ pc = "idle" => finding[catalog] = "passed" /\ install[catalog] = "installed"

WorkGoesOnlyToVersionsThatPassed ==
    \A ch \in Chats : turn[ch] \in ActiveTurnStates => finding[chatVersion[ch]] = "passed"

RunningTurnKeepsItsVersion ==
    \A ch \in Chats : turn[ch] \in ActiveTurnStates => install[chatVersion[ch]] = "installed"

=============================================================================
