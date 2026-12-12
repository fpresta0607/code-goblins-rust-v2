------------------------------ MODULE AppUpdate ------------------------------
EXTENDS Naturals

CONSTANTS MaxVersion, MaxRestarts, MaxTurns

NoVersion == 0
Versions == 1..MaxVersion
Settled == {"idle", "switched", "returned", "rolled_back"}
InProgress ==
    {"pending_download", "pending_verify", "pending_package", "pending_engine",
     "waiting_for_quiet", "switching"}
Returning == {"returned", "rolled_back"}
Fetching == {"pending_download", "pending_verify"}
Pending == {"pending_package", "pending_engine"}
BeforeThePackage == Fetching \cup {"pending_package"}

VARIABLES
    phase, current, asked,
    shell, package, askedHere,
    engine, selection, folders, answered, schema,
    refused, turns, restarts

update == <<phase, current, asked>>
shells == <<shell, package, askedHere>>
engines == <<engine, selection, folders, answered, schema>>
vars == <<update, shells, engines, refused, turns, restarts>>

TypeOK ==
    /\ phase \in Settled \cup InProgress
    /\ current \in Versions
    /\ asked \in Versions \cup {NoVersion}
    /\ shell \in Versions \cup {NoVersion}
    /\ package \in Versions
    /\ askedHere \in BOOLEAN
    /\ engine \in Versions \cup {NoVersion}
    /\ selection \in Versions
    /\ folders \subseteq Versions
    /\ answered \subseteq Versions
    /\ schema \in Versions
    /\ refused \subseteq Versions
    /\ turns \in 0..MaxTurns
    /\ restarts \in 0..MaxRestarts

Init ==
    /\ phase = "idle"
    /\ current = 1
    /\ asked = NoVersion
    /\ shell = 1
    /\ package = 1
    /\ askedHere = FALSE
    /\ engine = 1
    /\ selection = 1
    /\ folders = {1}
    /\ answered = {1}
    /\ schema = 1
    /\ refused = {}
    /\ turns = 0
    /\ restarts = 0

Ask(v) ==
    /\ phase \in Settled
    /\ shell # NoVersion
    /\ engine # NoVersion
    /\ v > current
    /\ phase' = "pending_download"
    /\ asked' = v
    /\ askedHere' = TRUE
    /\ refused' = refused \ {v}
    /\ UNCHANGED <<current, shell, package, engines, turns, restarts>>

Download ==
    /\ phase = "pending_download"
    /\ askedHere
    /\ phase' = "pending_verify"
    /\ UNCHANGED <<current, asked, shells, engines, refused, turns, restarts>>

Verify ==
    /\ phase = "pending_verify"
    /\ askedHere
    /\ phase' = "pending_package"
    /\ UNCHANGED <<current, asked, shells, engines, refused, turns, restarts>>

SignatureRefused ==
    /\ phase = "pending_verify"
    /\ askedHere
    /\ phase' = "rolled_back"
    /\ refused' = refused \cup {asked}
    /\ UNCHANGED <<current, asked, shells, engines, turns, restarts>>

PackageAlreadyInstalled ==
    /\ phase = "pending_package"
    /\ shell = asked
    /\ phase' = "pending_engine"
    /\ UNCHANGED <<current, asked, shells, engines, refused, turns, restarts>>

PackageFails ==
    /\ \/ phase = "pending_download"
       \/ phase = "pending_package" /\ shell # asked
    /\ askedHere
    /\ phase' = "rolled_back"
    /\ refused' = refused \cup {asked}
    /\ UNCHANGED <<current, asked, shells, engines, turns, restarts>>

PackageInstalledBeforeRestart ==
    /\ phase = "pending_package"
    /\ askedHere
    /\ asked > shell
    /\ package' = asked
    /\ phase' = "pending_engine"
    /\ shell' = NoVersion
    /\ askedHere' = FALSE
    /\ UNCHANGED <<current, asked, engines, refused, turns, restarts>>

InstallerExitsTheShell ==
    /\ phase = "pending_package"
    /\ askedHere
    /\ asked > shell
    /\ package' \in {package, asked}
    /\ shell' = NoVersion
    /\ askedHere' = FALSE
    /\ UNCHANGED <<update, engines, refused, turns, restarts>>

PackageStep ==
    \/ Download
    \/ Verify
    \/ SignatureRefused
    \/ PackageFails
    \/ PackageInstalledBeforeRestart
    \/ InstallerExitsTheShell

ShellStarts ==
    /\ shell = NoVersion
    /\ shell' = package
    /\ IF phase \in Fetching
          THEN /\ phase' = "rolled_back"
               /\ refused' = refused \cup {asked}
       ELSE IF phase \in Pending
          THEN IF package = asked
                  THEN /\ phase' = "pending_engine"
                       /\ UNCHANGED refused
                  ELSE /\ phase' = "rolled_back"
                       /\ refused' = refused \cup {asked}
          ELSE UNCHANGED <<phase, refused>>
    /\ UNCHANGED <<current, asked, package, askedHere, engines, turns, restarts>>

ShellStops ==
    /\ shell # NoVersion
    /\ restarts < MaxRestarts
    /\ restarts' = restarts + 1
    /\ shell' = NoVersion
    /\ askedHere' = FALSE
    /\ engine' \in IF turns = 0 THEN {engine, NoVersion} ELSE {engine}
    /\ UNCHANGED <<update, package, selection, folders, answered, schema, refused, turns>>

PrepareEngine ==
    /\ phase = "pending_engine"
    /\ shell = asked
    /\ folders' = folders \cup {asked}
    /\ \/ /\ phase' = "waiting_for_quiet"
          /\ UNCHANGED refused
       \/ /\ phase' = "rolled_back"
          /\ refused' = refused \cup {asked}
    /\ UNCHANGED <<current, asked, shells, engine, selection, answered, schema, turns, restarts>>

StartSelected ==
    /\ shell # NoVersion
    /\ engine = NoVersion
    /\ phase # "switching"
    /\ selection = current
    /\ engine' = selection
    /\ schema' = IF selection > schema THEN selection ELSE schema
    /\ UNCHANGED <<update, shells, selection, folders, answered, refused, turns, restarts>>

StopWhenQuiet ==
    /\ phase = "waiting_for_quiet"
    /\ shell # NoVersion
    /\ engine = current
    /\ turns = 0
    /\ engine' = NoVersion
    /\ phase' = "switching"
    /\ UNCHANGED <<current, asked, shells, selection, folders, answered, schema, refused, turns,
                   restarts>>

StartNewEngine ==
    /\ phase = "switching"
    /\ shell = asked
    /\ engine = NoVersion
    /\ selection' = asked
    /\ schema' = asked
    /\ \/ /\ engine' = asked
          /\ answered' = answered \cup {asked}
          /\ UNCHANGED <<phase, refused>>
       \/ /\ phase' = "returned"
          /\ refused' = refused \cup {asked}
          /\ UNCHANGED <<engine, answered>>
    /\ UNCHANGED <<current, asked, shells, folders, turns, restarts>>

RecordSwitched ==
    /\ phase = "switching"
    /\ shell # NoVersion
    /\ engine = asked
    /\ phase' = "switched"
    /\ current' = asked
    /\ asked' = NoVersion
    /\ UNCHANGED <<shells, engines, refused, turns, restarts>>

Return ==
    /\ phase = "returned"
    /\ shell # NoVersion
    /\ selection # current
    /\ selection' = current
    /\ schema' = current
    /\ UNCHANGED <<update, shells, engine, folders, answered, refused, turns, restarts>>

RemoveFolder(v) ==
    /\ phase \in Settled
    /\ v \in folders
    /\ v \notin {current, selection, engine}
    /\ folders' = folders \ {v}
    /\ UNCHANGED <<update, shells, engine, selection, answered, schema, refused, turns, restarts>>

StartTurn ==
    /\ engine # NoVersion
    /\ turns < MaxTurns
    /\ turns' = turns + 1
    /\ UNCHANGED <<update, shells, engines, refused, restarts>>

EndTurn ==
    /\ turns > 0
    /\ turns' = turns - 1
    /\ UNCHANGED <<update, shells, engines, refused, restarts>>

Next ==
    \/ \E v \in Versions : Ask(v)
    \/ PackageAlreadyInstalled
    \/ PackageStep
    \/ ShellStarts
    \/ ShellStops
    \/ PrepareEngine
    \/ StartSelected
    \/ StopWhenQuiet
    \/ StartNewEngine
    \/ RecordSwitched
    \/ Return
    \/ \E v \in Versions : RemoveFolder(v)
    \/ StartTurn
    \/ EndTurn

Fairness ==
    /\ WF_vars(PackageAlreadyInstalled)
    /\ WF_vars(PackageStep)
    /\ WF_vars(ShellStarts)
    /\ WF_vars(PrepareEngine)
    /\ WF_vars(StartSelected)
    /\ SF_vars(StopWhenQuiet)
    /\ WF_vars(StartNewEngine)
    /\ WF_vars(RecordSwitched)
    /\ WF_vars(Return)
    /\ WF_vars(EndTurn)

Spec == Init /\ [][Next]_vars /\ Fairness

SelectedEngineAnsweredOutsideSwitching == phase # "switching" => current \in answered

RunningEngineAnsweredOutsideSwitching ==
    engine # NoVersion /\ phase # "switching" => engine \in answered

PreviousVersionKeptUntilSwitched == phase \in InProgress \cup Returning => current \in folders

SelectedEngineIsInstalled ==
    /\ selection \in folders
    /\ engine # NoVersion => engine \in folders

ReturnedVersionWaitsForANewAsk == phase \in InProgress => asked \notin refused

UpdateGoesOnlyToAHigherVersion == phase \in InProgress \cup Returning => asked > current

PackageStepOnlyInTheShellThatAsked ==
    phase \in BeforeThePackage /\ shell # NoVersion => askedHere

NoTurnOutlivesItsEngine == turns > 0 => engine # NoVersion

EngineNeverRunsOnANewerState == engine # NoVersion => schema <= engine

OnlyAnAskLeavesASettledState ==
    [][(phase \in Settled /\ phase' # phase) => (phase' = "pending_download" /\ asked' > current)]_vars

OnlyAVerifiedDownloadReachesThePackage ==
    [][(phase # "pending_package" /\ phase' = "pending_package") => phase = "pending_verify"]_vars

OnlyThePackageStepInstallsAPackage ==
    [][package' # package => phase = "pending_package" /\ asked > shell]_vars

OnlyAQuietEngineStartsTheSwitch ==
    [][(phase # "switching" /\ phase' = "switching") =>
           (phase = "waiting_for_quiet" /\ turns = 0 /\ engine' = NoVersion)]_vars

AnUpdateEndsOnceTheEngineIsQuietNowAndThen ==
    []<>(turns = 0) => (phase \in InProgress ~> phase \in Settled)

AReturnSelectsThePreviousVersion == phase = "returned" ~> selection = current

=============================================================================
