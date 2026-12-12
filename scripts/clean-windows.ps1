param(
    [Parameter(Mandatory)][ValidateSet('Bootstrap', 'Reuse')][string]$Scenario,
    [Parameter(Mandatory)][ValidateSet('Install', 'Resume', 'Crash', 'Verify', 'Remove')][string]$Step,
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-fA-F]{64}$')][string]$Sha256,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-f]{40}$')][string]$Commit,
    [Parameter(Mandatory)][ValidateNotNullOrEmpty()][string]$Publisher,
    [ValidatePattern('^\d+(\.\d+){3}$')][string]$BrowserVersion
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Select-CleanUbuntu([string[]]$Rows) {
    $names = foreach ($row in $Rows) {
        if ($row.Replace([string][char]0, '') -match '^\s*\*?\s*(Ubuntu(?:-\d+\.\d+)?)\s+\S.+?\s+([12])\s*$') {
            if ($Matches[2] -ne '2') { throw 'Ubuntu is registered as WSL1.' }
            $Matches[1]
        }
    }
    if (@($names).Count -ne 1 -or !$names) { throw 'Expected one unambiguous WSL2 Ubuntu.' }
    return $names
}

function Assert-CandidateSignature([string]$Path) {
    $signature = Get-AuthenticodeSignature -LiteralPath $Path
    if ($signature.Status -ne 'Valid' -or !$signature.TimeStamperCertificate -or
        $signature.SignerCertificate.GetNameInfo('SimpleName', $false) -cne $Publisher) {
        throw 'The candidate lacks a valid timestamped signature from the expected publisher.'
    }
}

function Invoke-CleanUbuntu([string]$Action) {
    $rows = wsl.exe --list --verbose
    if ($LASTEXITCODE) { throw 'WSL could not list distributions.' }
    $distribution = Select-CleanUbuntu $rows
    if ($Scenario -eq 'Bootstrap' -and $distribution -ne 'Ubuntu-24.04') { throw 'Bootstrap did not create Ubuntu 24.04.' }
    $userOptions = @()
    if ($Scenario -eq 'Bootstrap') {
        $ordinary = wsl.exe --distribution $distribution --exec id -nu 1000
        if ($LASTEXITCODE -or $ordinary -cnotmatch '^[a-z_][a-z0-9_-]*$') { throw 'No bootstrap user in Ubuntu.' }
        $userOptions = @('--user', $ordinary)
    }
    $probe = @'
set -eu
test "$(id -u)" -gt 0
grep -qi microsoft-standard-WSL2 /proc/sys/kernel/osrelease
grep -qx ID=ubuntu /etc/os-release
cd "$HOME"
root=.local/share/code-goblins-v2
state=.local/state/goblins-v2
project=clean-goblins-project
if [ "$1" = Before ]; then
    for path in "$root" "$state" "$project" clean-goblins-backup; do test ! -e "$path" && test ! -L "$path" || exit 1; done
    for tool in goblinsd herdr-core hc; do if command -v "$tool" >/dev/null; then exit 1; fi; done
    exit 0
fi
test -O "$state/state.sqlite3"
test "$(stat -c %a "$state/state.sqlite3")" = 600
binary="$HOME/$root/versions/$2/bin/goblinsd"
herdr="$HOME/$root/herdr-core/0.1.23/herdr-core"
cli() { "$binary" --state-dir "$HOME/$state" "$@"; }
retained() {
    test "$(git -C "$project" status --porcelain)" = ' M work'
    sha256sum "$state/keep" "$project/work" "$project/.git/refs/heads/unlanded" | sha256sum | cut -d ' ' -f 1
}
if [ "$1" = After ] || [ "$1" = Reinstalled ]; then
    test -d clean-goblins-backup
    test ! -e "$binary"
    sha256sum --check --quiet clean-goblins-checks
    retained
    exit 0
fi
test "$(cat "$root/versions/$2/SOURCE_COMMIT")" = "$2"
if [ "$1" = Remove ]; then
    if cli uninstall --remove-data --backup "$HOME/clean-goblins-backup" --confirm >/dev/null 2>&1; then exit 1; fi
    test ! -e clean-goblins-backup
    cli stop --if-quiet >/dev/null
    cli uninstall | python3 -c 'import json,sys; sys.exit(1 if json.load(sys.stdin)["confirmed"] else 0)'
    cli uninstall --backup "$HOME/clean-goblins-backup" --confirm >/dev/null
    test -f clean-goblins-backup/manifest.json
    test -f clean-goblins-backup/state.sqlite3
    (set -C; find clean-goblins-backup -type f -exec sha256sum {} + >clean-goblins-checks)
    sha256sum "$state/state.sqlite3" "$state/installation.json" >>clean-goblins-checks
    retained
    exit 0
fi
for tool in git python3 bwrap node npx openssl Xvfb pasta; do
    case "$(command -v "$tool")" in /mnt/*|'') exit 1;; esac
done
test -x "$herdr"
cli setup | python3 -c 'import json,sys
report = json.load(sys.stdin)
rows = {r["id"]:r for r in report["dependencies"]}
required = any("browser" in step["prepares"] for step in report["preparation"]) or rows["browser"]["is_current"] is not None
ready = rows["browser"]["found"] and rows["browser"]["version"] == sys.argv[1]
sys.exit(0 if rows["herdr_core"]["is_current"] and (ready or (not required and sys.argv[1] == "unavailable")) else 1)' "$3"
if [ "$3" != unavailable ]; then
    "$state/browser/$3/chrome-headless-shell-linux64/chrome-headless-shell" --version | awk -v version="$3" '{for(i=1;i<=NF;i++) if($i==version) found=1} END{exit !found}'
fi
if [ "$1" = Crash ]; then
    mkdir "$project"
    git -C "$project" init -q -b unlanded
    echo committed >"$project/work"
    git -C "$project" add work
    git -C "$project" -c user.name=Fixture -c user.email=fixture@example.invalid commit -qm fixture
    echo uncommitted >"$project/work"
    echo retained >"$state/keep"
    cli project add --id fixture --name Fixture --cwd "$HOME/$project" >/dev/null
fi
cli project list | python3 -c 'import json,sys
rows=json.load(sys.stdin)
sys.exit(0 if any(r["id"]=="fixture" for r in rows["projects"]) else 1)'
retained
exit 0

'@
    $result = $probe.Replace([string][char]13, '') | wsl.exe --distribution $distribution @userOptions --exec sh -s -- $Action $Commit $BrowserVersion
    if ($LASTEXITCODE) { throw "Ubuntu verification failed during $Action." }
    if ($Action -ne 'Before' -and ([string]$result -cnotmatch '\A[0-9a-f]{64}\z')) { throw 'Invalid retained data digest.' }
    return $result
}

function Invoke-CleanMsi([string]$Operation) {
    $process = Start-Process msiexec.exe -ArgumentList $Operation, ('"' + $Installer + '"'), '/passive', '/norestart' -Wait -PassThru
    if ($process.ExitCode -notin 0, 3010) { throw "Windows Installer returned $($process.ExitCode)." }
    return $process.ExitCode
}

function Test-CleanReinstall([string]$Retained) {
    if ((Invoke-CleanMsi /x) -ne 0 -or (Test-Path -LiteralPath $program) -or (Invoke-CleanUbuntu After) -cne $Retained) {
        throw 'MSI removal or retained work verification incomplete.'
    }
    if ((Invoke-CleanMsi /i) -ne 0 -or !(Test-Path -LiteralPath $program)) { throw 'MSI reinstall incomplete.' }
    Assert-CandidateSignature $program
    if ((Invoke-CleanUbuntu Reinstalled) -cne $Retained) { throw 'MSI reinstall changed retained work.' }
}

if ($MyInvocation.InvocationName -eq '.') { return }
$principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
if ($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'Use an ordinary desktop session.' }
if (!$BrowserVersion) { $BrowserVersion = 'unavailable' }
$Installer = (Resolve-Path -LiteralPath $Installer).Path
if ([IO.Path]::GetFileName($Installer) -cnotmatch '^Code-Goblins_(\d+\.\d+\.\d+(-\d+)?)_x64\.msi$') { throw 'Unexpected installer name.' }
$version = $Matches[1]
if ((Get-FileHash -LiteralPath $Installer -Algorithm SHA256).Hash -ne $Sha256) { throw 'Installer digest mismatch.' }
Assert-CandidateSignature $Installer
$program = Join-Path $env:ProgramFiles 'Code Goblins\goblins-desktop.exe'
$checkpoint = Join-Path $env:LOCALAPPDATA 'clean-goblins.json'
$boot = (Get-CimInstance Win32_OperatingSystem).LastBootUpTime.ToUniversalTime().Ticks.ToString()
$desktop = @(Get-Process -Name goblins-desktop -ErrorAction SilentlyContinue)
if ($Step -eq 'Install') {
    if ($desktop.Count -or (Test-Path $program) -or (Test-Path $checkpoint) -or
        (Test-Path "$env:LOCALAPPDATA\com.codegoblins.desktop") -or (Test-Path "$env:APPDATA\com.codegoblins.desktop")) {
        throw 'Use a clean Windows profile and machine.'
    }
    if ($Scenario -eq 'Reuse') {
        Invoke-CleanUbuntu Before
    } elseif ((Test-Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Lxss') -and
        (Get-ChildItem 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Lxss' | Where-Object { $_.PSChildName -match '^\{' })) {
        throw 'Bootstrap requires no registered distributions.'
    }
    $record = [pscustomobject]@{ scenario=$Scenario; commit=$Commit; msi_sha256=$Sha256; version=$version; browser=$BrowserVersion
        phase='Installed'; boot=$boot; restarted=$false; retained=''; platform='Windows WSL2'; fixture=$true; restartRequired=$false }
    $exitCode = Invoke-CleanMsi /i
    $record.restartRequired = $exitCode -eq 3010
    $record | ConvertTo-Json | Set-Content -LiteralPath $checkpoint
    if ($exitCode -eq 3010) { Write-Output 'Restart Windows, then run Resume with the same candidate.'; return }
} else {
    $record = Get-Content -LiteralPath $checkpoint -Raw | ConvertFrom-Json
    if ($record.commit -cne $Commit -or $record.scenario -ne $Scenario -or $record.msi_sha256 -ne $Sha256 -or
        $record.browser -cne $BrowserVersion -or $record.version -cne $version) { throw 'Checkpoint belongs to another candidate.' }
    $expected = @{ Resume='Installed'; Crash='Installed'; Verify='Crashed'; Remove='Recovered' }
    if ($record.phase -ne $expected[$Step]) { throw 'Step does not match the checkpoint.' }
    $record.restarted = $record.boot -ne $boot
    if ($record.restartRequired -and !$record.restarted) { throw 'Restart Windows before resuming.' }
}
Assert-CandidateSignature $program
if ($desktop.Count -gt 1 -or ($desktop.Count -and $desktop[0].Path -ne $program)) { throw 'Unexpected desktop process.' }
switch ($Step) {
    { $_ -in 'Install', 'Resume' } {
        if (!$desktop.Count) { Start-Process -FilePath $program }
        Write-Output 'Complete the setup cards locally without signing in. After a requested reboot run Resume. With Home open run Crash.'
    }
    'Crash' {
        if (!$desktop.Count -or !$desktop[0].MainWindowHandle) { throw 'Open the installed desktop first.' }
        $record.retained = Invoke-CleanUbuntu Crash
        $record.phase = 'Crashed'
        $record | ConvertTo-Json | Set-Content -LiteralPath $checkpoint
        $desktop[0].Kill()
        if (!$desktop[0].WaitForExit(15000)) { throw 'Desktop did not exit.' }
        Start-Process -FilePath $program
        Write-Output 'After Home opens run Verify.'
    }
    'Verify' {
        if (!$desktop.Count -or !$desktop[0].MainWindowHandle -or (Invoke-CleanUbuntu Verify) -cne $record.retained) {
            throw 'Recovery failed.'
        }
        $record.phase = 'Recovered'
        Write-Output 'Choose Quit desktop from the tray, then run Remove.'
    }
    'Remove' {
        if ($desktop.Count) { throw 'Quit the desktop first.' }
        if ((Invoke-CleanUbuntu Remove) -cne $record.retained) { throw 'Retention failed before MSI removal.' }
        Test-CleanReinstall $record.retained
        $record.phase = 'Reinstalled'
        $record.PSObject.Properties.Remove('boot')
    }
}
$record | ConvertTo-Json | Set-Content -LiteralPath $checkpoint
