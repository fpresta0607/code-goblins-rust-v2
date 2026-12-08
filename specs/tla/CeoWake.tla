------------------------------- MODULE CeoWake -------------------------------
EXTENDS Naturals, FiniteSets

CONSTANTS Workers, Clients, FirstCeo, SuccessorCeo, MaxRestarts

Chats == {FirstCeo, SuccessorCeo}
Decisions == {"approve", "decline"}
MaxOutcomes == Cardinality(Workers) + 2
OutcomeIndexes == 1..MaxOutcomes
WakeIds == 1..MaxOutcomes
NoWakeId == 0
TurnIds == {NoWakeId} \cup WakeIds
NoWake == [id |-> NoWakeId, chat |-> FirstCeo, enqueued |-> FALSE]
PendingWakes == {NoWake} \cup [id : WakeIds, chat : Chats, enqueued : BOOLEAN]
TurnStates == {"none", "queued", "launching", "running", "completed", "uncertain", "cancelled"}
EndedTurnStates == {"none", "completed", "cancelled"}
MessageStates == {"absent", "pending", "dispatched"}
WorkerTaskStates == {"working", "ready", "asking"}
ProposalStates == {"pending"} \cup Decisions
NodePhases == {"none", "pending", "dispatching", "linked", "uncertain"}
ClientStates == {"idle", "sent", "committed_ok", "accepted", "refused", "lost"}
InFlight == {"idle", "herdr_run", "create_task", "mark_enqueued"}

VARIABLES
    outcomes, workerTask,
    ceo, hasTurn,
    cursor, pending, nextWakeId,
    message, turn,
    proposal, resolutions, node, tasksCreated,
    pc, launchingChat, restarts,
    client, choice,
    covers, misdirected

work == <<outcomes, workerTask>>
binding == <<ceo, hasTurn>>
wake == <<cursor, pending, nextWakeId>>
chat == <<message, turn>>
decision == <<proposal, resolutions, node, tasksCreated>>
controller == <<pc, launchingChat, restarts>>
clients == <<client, choice>>
history == <<covers, misdirected>>
vars == <<work, binding, wake, chat, decision, controller, clients, history>>

TypeOK ==
    /\ outcomes \in 0..MaxOutcomes
    /\ workerTask \in [Workers -> WorkerTaskStates]
    /\ ceo \in Chats
    /\ hasTurn \in [Chats -> BOOLEAN]
    /\ cursor \in 0..MaxOutcomes
    /\ pending \in PendingWakes
    /\ nextWakeId \in 1..(MaxOutcomes + 1)
    /\ message \in [Chats -> [WakeIds -> MessageStates]]
    /\ turn \in [Chats -> [id : TurnIds, state : TurnStates, launches : 0..2]]
    /\ proposal \in ProposalStates
    /\ resolutions \in 0..2
    /\ node \in NodePhases
    /\ tasksCreated \in 0..2
    /\ pc \in InFlight
    /\ launchingChat \in Chats
    /\ restarts \in 0..MaxRestarts
    /\ client \in [Clients -> ClientStates]
    /\ choice \in Decisions
    /\ covers \in [WakeIds -> SUBSET OutcomeIndexes]
    /\ misdirected \subseteq WakeIds

Init ==
    /\ outcomes = 0
    /\ workerTask = [w \in Workers |-> "working"]
    /\ ceo = FirstCeo
    /\ hasTurn = [ch \in Chats |-> ch = FirstCeo]
    /\ cursor = 0
    /\ pending = NoWake
    /\ nextWakeId = 1
    /\ message = [ch \in Chats |-> [id \in WakeIds |-> "absent"]]
    /\ turn = [ch \in Chats |->
                 [id |-> NoWakeId, state |-> IF ch = FirstCeo THEN "completed" ELSE "none", launches |-> 0]]
    /\ proposal = "pending"
    /\ resolutions = 0
    /\ node = "none"
    /\ tasksCreated = 0
    /\ pc = "idle"
    /\ launchingChat = FirstCeo
    /\ restarts = 0
    /\ client = [c \in Clients |-> "idle"]
    /\ choice \in Decisions
    /\ covers = [id \in WakeIds |-> {}]
    /\ misdirected = {}

WakeIsOutstanding ==
    \/ message[pending.chat][pending.id] = "pending"
    \/ /\ turn[pending.chat].id = pending.id
       /\ turn[pending.chat].state \notin EndedTurnStates

UnreportedOutcomes == {i \in OutcomeIndexes : cursor < i /\ i <= outcomes}

AdvanceQueue(ch) ==
    /\ pc = "idle"
    /\ turn[ch].state \in EndedTurnStates
    /\ \E id \in WakeIds :
        /\ message[ch][id] = "pending"
        /\ message' = [message EXCEPT ![ch][id] = "dispatched"]
        /\ turn' = [turn EXCEPT ![ch] = [id |-> id, state |-> "queued", launches |-> 0]]
    /\ UNCHANGED <<work, binding, wake, decision, controller, clients, history>>

ClaimLaunch(ch) ==
    /\ pc = "idle"
    /\ turn[ch].state = "queued"
    /\ turn' = [turn EXCEPT ![ch].state = "launching"]
    /\ pc' = "herdr_run"
    /\ launchingChat' = ch
    /\ UNCHANGED <<work, binding, wake, message, decision, restarts, clients, history>>

HerdrRun ==
    /\ pc = "herdr_run"
    /\ turn' = [turn EXCEPT ![launchingChat].state = "running",
                            ![launchingChat].launches = @ + 1]
    /\ pc' = "idle"
    /\ UNCHANGED <<work, binding, wake, message, decision, launchingChat, restarts, clients,
                   history>>

LinkObservedTask ==
    /\ pc = "idle"
    /\ node = "dispatching"
    /\ tasksCreated > 0
    /\ node' = "linked"
    /\ UNCHANGED <<work, binding, wake, chat, proposal, resolutions, tasksCreated, controller,
                   clients, history>>

MarkUnobservedClaimUncertain ==
    /\ pc = "idle"
    /\ node = "dispatching"
    /\ tasksCreated = 0
    /\ node' = "uncertain"
    /\ outcomes' = outcomes + 1
    /\ UNCHANGED <<workerTask, binding, wake, chat, proposal, resolutions, tasksCreated,
                   controller, clients, history>>

ClaimNode ==
    /\ pc = "idle"
    /\ node = "pending"
    /\ node' = "dispatching"
    /\ pc' = "create_task"
    /\ UNCHANGED <<work, binding, wake, chat, proposal, resolutions, tasksCreated, launchingChat,
                   restarts, clients, history>>

CreateTask ==
    /\ pc = "create_task"
    /\ tasksCreated' = tasksCreated + 1
    /\ pc' = "idle"
    /\ UNCHANGED <<work, binding, wake, chat, proposal, resolutions, node, launchingChat,
                   restarts, clients, history>>

DispatchError ==
    /\ pc = "create_task"
    /\ node' = "uncertain"
    /\ outcomes' = outcomes + 1
    /\ pc' = "idle"
    /\ UNCHANGED <<workerTask, binding, wake, chat, proposal, resolutions, tasksCreated,
                   launchingChat, restarts, clients, history>>

RetargetWake ==
    /\ pc = "idle"
    /\ pending.id # NoWakeId
    /\ ~pending.enqueued
    /\ pending.chat # ceo
    /\ hasTurn[ceo]
    /\ IF message[pending.chat][pending.id] = "absent"
       THEN pending' = [pending EXCEPT !.chat = ceo]
       ELSE pending' = [pending EXCEPT !.enqueued = TRUE]
    /\ UNCHANGED <<work, binding, cursor, nextWakeId, chat, decision, controller, clients,
                   history>>

ClearDeliveredWake ==
    /\ pc = "idle"
    /\ pending.id # NoWakeId
    /\ pending.enqueued
    /\ ~WakeIsOutstanding
    /\ pending' = NoWake
    /\ UNCHANGED <<work, binding, cursor, nextWakeId, chat, decision, controller, clients,
                   history>>

PrepareWake ==
    /\ pc = "idle"
    /\ pending.id = NoWakeId
    /\ hasTurn[ceo]
    /\ UnreportedOutcomes # {}
    /\ pending' = [id |-> nextWakeId, chat |-> ceo, enqueued |-> FALSE]
    /\ covers' = [covers EXCEPT ![nextWakeId] = UnreportedOutcomes]
    /\ nextWakeId' = nextWakeId + 1
    /\ cursor' = outcomes
    /\ UNCHANGED <<work, binding, chat, decision, controller, clients, misdirected>>

EnqueueWake ==
    /\ pc = "idle"
    /\ pending.id # NoWakeId
    /\ ~pending.enqueued
    /\ pending.chat = ceo
    /\ message' = [message EXCEPT ![pending.chat][pending.id] =
                     IF @ = "absent" THEN "pending" ELSE @]
    /\ pc' = "mark_enqueued"
    /\ UNCHANGED <<work, binding, wake, turn, decision, launchingChat, restarts, clients,
                   history>>

MarkWakeEnqueued ==
    /\ pc = "mark_enqueued"
    /\ pending' = [pending EXCEPT !.enqueued = TRUE]
    /\ pc' = "idle"
    /\ UNCHANGED <<work, binding, cursor, nextWakeId, chat, decision, launchingChat, restarts,
                   clients, history>>

ControllerRestarts ==
    /\ restarts < MaxRestarts
    /\ restarts' = restarts + 1
    /\ pc' = "idle"
    /\ turn' = [ch \in Chats |->
                  IF turn[ch].state = "launching" THEN [turn[ch] EXCEPT !.state = "uncertain"]
                  ELSE turn[ch]]
    /\ client' = [c \in Clients |->
                    IF client[c] \in {"sent", "committed_ok"} THEN "lost"
                    ELSE client[c]]
    /\ UNCHANGED <<work, binding, wake, message, decision, launchingChat, choice, history>>

WorkerTaskReady(w) ==
    /\ workerTask[w] = "working"
    /\ workerTask' = [workerTask EXCEPT ![w] = "ready"]
    /\ outcomes' = outcomes + 1
    /\ UNCHANGED <<binding, wake, chat, decision, controller, clients, history>>

AskOwner(w) ==
    /\ workerTask[w] = "working"
    /\ workerTask' = [workerTask EXCEPT ![w] = "asking"]
    /\ outcomes' = outcomes + 1
    /\ UNCHANGED <<binding, wake, chat, decision, controller, clients, history>>

ClientSendsDecision(c) ==
    /\ client[c] \in {"idle", "lost"}
    /\ client' = [client EXCEPT ![c] = "sent"]
    /\ UNCHANGED <<work, binding, wake, chat, decision, controller, choice, history>>

ResolveProposal(c) ==
    /\ client[c] = "sent"
    /\ IF proposal = "pending"
       THEN /\ proposal' = choice
            /\ resolutions' = resolutions + 1
            /\ node' = IF choice = "approve" THEN "pending" ELSE node
            /\ outcomes' = outcomes + 1
            /\ client' = [client EXCEPT ![c] = "committed_ok"]
       ELSE /\ client' = [client EXCEPT ![c] = IF proposal = choice THEN "committed_ok" ELSE "refused"]
            /\ UNCHANGED <<proposal, resolutions, node, outcomes>>
    /\ UNCHANGED <<workerTask, binding, wake, chat, tasksCreated, controller, choice, history>>

ClientReadsReply(c) ==
    /\ client[c] = "committed_ok"
    /\ client' = [client EXCEPT ![c] = "accepted"]
    /\ UNCHANGED <<work, binding, wake, chat, decision, controller, choice, history>>

SucceedCeo ==
    /\ ceo = FirstCeo
    /\ ceo' = SuccessorCeo
    /\ UNCHANGED <<work, hasTurn, wake, chat, decision, controller, clients, history>>

StartCeo ==
    /\ ~hasTurn[ceo]
    /\ hasTurn' = [hasTurn EXCEPT ![ceo] = TRUE]
    /\ turn' = [turn EXCEPT ![ceo] = [id |-> NoWakeId, state |-> "completed", launches |-> 0]]
    /\ UNCHANGED <<work, ceo, wake, message, decision, controller, clients, history>>

CeoTurnEnds(ch) ==
    /\ turn[ch].state = "running"
    /\ turn' = [turn EXCEPT ![ch].state = "completed"]
    /\ UNCHANGED <<work, binding, wake, message, decision, controller, clients, history>>

OwnerCancelsUncertainTurn(ch) ==
    /\ turn[ch].state = "uncertain"
    /\ turn' = [turn EXCEPT ![ch].state = "cancelled"]
    /\ UNCHANGED <<work, binding, wake, message, decision, controller, clients, history>>

ControllerStep ==
    \/ \E ch \in Chats : AdvanceQueue(ch) \/ ClaimLaunch(ch)
    \/ HerdrRun
    \/ LinkObservedTask
    \/ MarkUnobservedClaimUncertain
    \/ ClaimNode
    \/ CreateTask
    \/ DispatchError
    \/ RetargetWake
    \/ ClearDeliveredWake
    \/ PrepareWake
    \/ EnqueueWake
    \/ MarkWakeEnqueued

Environment ==
    \/ \E w \in Workers : WorkerTaskReady(w) \/ AskOwner(w)
    \/ \E c \in Clients : ClientSendsDecision(c) \/ ResolveProposal(c) \/ ClientReadsReply(c)
    \/ SucceedCeo
    \/ StartCeo
    \/ \E ch \in Chats : CeoTurnEnds(ch) \/ OwnerCancelsUncertainTurn(ch)

Next == ControllerStep \/ ControllerRestarts \/ Environment

Spec ==
    /\ Init
    /\ [][Next]_vars
    /\ WF_vars(ControllerStep)
    /\ WF_vars(StartCeo)
    /\ \A ch \in Chats : WF_vars(CeoTurnEnds(ch)) /\ WF_vars(OwnerCancelsUncertainTurn(ch))

PendingWakeMessages ==
    {<<ch, id>> \in Chats \X WakeIds : message[ch][id] = "pending"}
    \cup {<<ch, turn[ch].id>> : ch \in {x \in Chats : turn[x].id # NoWakeId /\ turn[x].state \notin EndedTurnStates}}

AtMostOneWakePending == Cardinality(PendingWakeMessages) <= 1

WakeReachesOneConversation ==
    /\ \A id \in WakeIds : Cardinality({ch \in Chats : message[ch][id] # "absent"}) <= 1
    /\ misdirected = {}

NoOutcomeReportedTwice ==
    \A a, b \in WakeIds : a # b => covers[a] \cap covers[b] = {}

DecisionTakesEffectAtMostOnce ==
    /\ resolutions <= 1
    /\ tasksCreated <= 1
    /\ node # "none" => proposal = "approve"

AcceptedDecisionIsKept ==
    \A c \in Clients : client[c] = "accepted" => proposal = choice

UncertainLaunchIsNeverRepeated ==
    /\ tasksCreated <= 1
    /\ \A ch \in Chats : turn[ch].launches <= 1

ReachedCeo(i) ==
    \E id \in WakeIds, ch \in Chats :
        /\ i \in covers[id]
        /\ id \notin misdirected
        /\ message[ch][id] = "dispatched"

OutcomesThatHappened ==
    Cardinality({w \in Workers : workerTask[w] # "working"})
    + resolutions
    + (IF node = "uncertain" THEN 1 ELSE 0)

EveryOutcomeWakesTheCeo ==
    <>[](/\ outcomes = OutcomesThatHappened
         /\ \A i \in OutcomeIndexes : i <= outcomes => ReachedCeo(i))

AcceptedDecisionTakesEffectOrIsReported ==
    <>[](proposal = "approve" => tasksCreated >= 1 \/ node = "uncertain")

=============================================================================
