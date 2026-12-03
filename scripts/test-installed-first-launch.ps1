param(
    [Parameter(Mandatory)][string]$Installer,
    [int]$AliveSeconds = 15,
    [int]$ProvisionSeconds = 60,
    [switch]$CheckConnectionUi,
    [switch]$CheckManagedDiagnostic,
    [string]$ServerArchiveManifest,
    [string]$ScreenshotDirectory
)

# Install the NSIS artifact into the default per-user layout (<LocalAppData>\Imp, the layout in which
# v0.3.1 crashed on first launch), start the installed desktop, and require it to stay alive for
# $AliveSeconds and to provision the Mudlet helper within $ProvisionSeconds. The installed app uses
# the real application identifier, so this runs only on a fresh profile (such as a CI runner): it
# refuses any existing installation, Imp settings, WebView data, or running Imp desktop rather than
# loading or changing them. The optional UI step additionally requires Node 24 and is for a fresh
# interactive Windows CI runner; it enables a temporary loopback-only WebView debugger.
# Optional screenshots contain only the synthetic Managed forms in the isolated WebView.
# The additional real-SSH scenario needs the stock Windows OpenSSH server on the disposable runner.
$ErrorActionPreference = 'Stop'
if ($ScreenshotDirectory -and !$CheckConnectionUi) { throw 'Screenshots require -CheckConnectionUi' }
if ($ServerArchiveManifest -and !$CheckConnectionUi) { throw 'Installed server binding requires -CheckConnectionUi' }
if ($ServerArchiveManifest) { $ServerArchiveManifest = (Resolve-Path -LiteralPath $ServerArchiveManifest).Path }
if ($CheckManagedDiagnostic -and (!$CheckConnectionUi -or $env:IMP_ACCEPTANCE_RUNNER -ne 'github-hosted')) {
    throw 'Real SSH acceptance requires -CheckConnectionUi on a disposable GitHub-hosted Windows runner'
}
$Config = Get-Content (Join-Path $PSScriptRoot '..\apps\desktop\src-tauri\tauri.conf.json') -Raw |
    ConvertFrom-Json
$Version = $Config.version
$InstallDir = Join-Path $env:LOCALAPPDATA 'Imp'
$Exe = Join-Path $InstallDir 'imp-desktop.exe'
$Bundle = Join-Path $InstallDir 'mudlet-bundle'
$Root = Join-Path $InstallDir 'mudlet'
$Provisioned = Join-Path $Root "versions\$Version"
$AppConfig = Join-Path ([Environment]::GetFolderPath('ApplicationData')) $Config.identifier
$TunnelConfig = Join-Path $AppConfig 'tunnel.json'
foreach ($Existing in @(
        $InstallDir,
        $AppConfig,
        (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) $Config.identifier))) {
    if (Test-Path $Existing) { throw "Refusing to run against existing Imp state: $Existing" }
}
if (Get-Process imp-desktop -ErrorAction SilentlyContinue) { throw 'Refusing to run while Imp is running' }

function Assert-RuntimePortsFree {
    $Ports = [Net.NetworkInformation.IPGlobalProperties]::GetIPGlobalProperties().GetActiveTcpListeners().Port
    foreach ($Port in 8787, 8788, 8789) {
        if ($Ports -contains $Port) { throw "Refusing to run with Imp runtime port $Port occupied" }
    }
}

Assert-RuntimePortsFree
if ($CheckConnectionUi) {
    $Node = (Get-Command node.exe).Source
    if ($env:WEBVIEW2_USER_DATA_FOLDER -or $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS) {
        throw 'Refusing to run with pre-existing WebView2 overrides'
    }
    # The Managed fixture is a literal loopback target; stock config files are fine, indirection is not.
    foreach ($SshConfig in @(
            (Join-Path ([Environment]::GetFolderPath('UserProfile')) '.ssh\config'),
            (Join-Path $env:ProgramData 'ssh\ssh_config'))) {
        if ((Test-Path $SshConfig) -and (Select-String -Path $SshConfig -Pattern '^\s*[^#\s]' -Quiet)) {
            throw "Refusing synthetic SSH with non-comment directives in $SshConfig"
        }
    }
    # Registry policy outranks the environment, so refuse any existing WebView2 policy values.
    $PolicyKeys = 'HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\UserDataFolder',
        'HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments'
    foreach ($Key in $PolicyKeys + ($PolicyKeys -replace '^HKLM:', 'HKCU:')) {
        if ((Test-Path $Key) -and (Get-Item $Key).GetValueNames()) { throw "Refusing to run with existing WebView2 policy: $Key" }
    }
    $Elevated = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
        [Security.Principal.WindowsBuiltInRole]::Administrator)
    if ($CheckManagedDiagnostic -and !$Elevated) { throw 'Real SSH acceptance needs the elevated disposable runner' }
    $PolicyActive = $false
    $CreatedPolicyKeys = @()
    Add-Type -Namespace Imp -Name Token -MemberDefinition @'
[DllImport("advapi32.dll", SetLastError = true)] static extern bool OpenProcessToken(IntPtr p, uint access, out IntPtr token);
[DllImport("advapi32.dll", SetLastError = true)] static extern bool GetTokenInformation(IntPtr token, int cls, IntPtr buffer, int length, out int needed);
[DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
public static int Rid(IntPtr process) {
    IntPtr token; int needed;
    if (!OpenProcessToken(process, 8, out token)) return -1;
    IntPtr buffer = Marshal.AllocHGlobal(256);
    try {
        if (!GetTokenInformation(token, 25, buffer, 256, out needed)) return -1;
        IntPtr sid = Marshal.ReadIntPtr(buffer);
        int count = Marshal.ReadByte(sid, 1);
        return Marshal.ReadInt32(sid, 8 + 4 * (count - 1));
    } finally { Marshal.FreeHGlobal(buffer); CloseHandle(token); }
}
public static int ElevationType(IntPtr process) {
    IntPtr token; int needed;
    if (!OpenProcessToken(process, 8, out token)) return -1;
    IntPtr buffer = Marshal.AllocHGlobal(8);
    try {
        if (!GetTokenInformation(token, 18, buffer, 8, out needed)) return -1;
        return Marshal.ReadInt32(buffer);
    } finally { Marshal.FreeHGlobal(buffer); CloseHandle(token); }
}
'@
    $WebView = Join-Path $InstallDir ('acceptance-webview-' + [guid]::NewGuid())
    $Reservation = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    $Reservation.Start()
    $DebugPort = $Reservation.LocalEndpoint.Port
    $Reservation.Stop()
    $WebViewArgs = "--no-proxy-server --remote-debugging-address=127.0.0.1 --remote-debugging-port=$DebugPort"
    if ($ScreenshotDirectory) {
        $ScreenshotDirectory = (New-Item -ItemType Directory -Path $ScreenshotDirectory).FullName
    }
}

function Test-Helper([string]$Directory) {
    (Test-Path (Join-Path $Directory 'imp-mudlet-helper.exe') -PathType Leaf) -and
    (Test-Path (Join-Path $Directory 'Imp.mpackage') -PathType Leaf) -and
    (Test-Path (Join-Path $Directory 'imp-mudlet-runtime') -PathType Container)
}

function Get-Staging { @(Get-ChildItem $Root -Force -Directory -Filter '.staging-*' -ErrorAction SilentlyContinue) }

function Test-Provisioned {
    $Current = Join-Path $Root 'current.txt'
    (Test-Path $Current -PathType Leaf) -and (Get-Content $Current -Raw).Trim() -eq "versions/$Version" -and
    (Test-Helper $Provisioned) -and (Test-Path (Join-Path $Root 'Imp.mpackage') -PathType Leaf) -and
    -not (Get-Staging)
}

function Get-Integrity($Process) {
    '0x{0:X}' -f [Imp.Token]::Rid($Process.Handle)
}

function Get-WebViewProcesses {
    @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object { $_.CommandLine })
}

function Get-OwnedWebViews($Process) {
    $Table = @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'")
    $Seen = @{}
    $Roots = @([uint32]$Process.Id)
    while ($Roots) {
        $Next = @($Table | Where-Object { $_.ParentProcessId -in $Roots -and !$Seen.ContainsKey($_.ProcessId) })
        $Roots = @(foreach ($Item in $Next) { $Item.ProcessId })
        foreach ($Item in $Next) { $Seen[$Item.ProcessId] = $true }
    }
    foreach ($Item in $Table | Where-Object { $Seen.ContainsKey($_.ProcessId) }) {
        try {
            $Child = [Diagnostics.Process]::GetProcessById([int]$Item.ProcessId)
            $null = $Child.Handle
            if ($Child.StartTime -ge $Process.StartTime -and
                [Math]::Abs(($Child.StartTime.ToUniversalTime() - $Item.CreationDate.ToUniversalTime()).TotalMilliseconds) -lt 1) {
                $Child
            } else { $Child.Dispose() }
        } catch { }
    }
}

# Diagnostics are Write-Host only (the caller's success stream carries the Process) and are limited to
# launcher-provided flag booleans, integrity/session/elevation facts, versions and child command-line
# matches; never the environment, process memory, credentials or account names.
function Write-LaunchEvidence([string]$Label, $Process, [bool]$LauncherEnv) {
    $All = Get-WebViewProcesses
    $Child = $All | Where-Object { $_.ParentProcessId -eq $Process.Id -and $_.CommandLine -notlike '*--type=*' } |
        Select-Object -First 1
    $Rid = -1; $Runtime = '<none>'; $Udf = $false; $Debug = $false; $Type = -1
    if ($Child) {
        try {
            $Rid = [Imp.Token]::Rid([Diagnostics.Process]::GetProcessById($Child.ProcessId).Handle)
            $Runtime = (Get-Item $Child.ExecutablePath).VersionInfo.FileVersion
        } catch { }
        $Udf = $Child.CommandLine.IndexOf($WebView, [StringComparison]::OrdinalIgnoreCase) -ge 0
        $Debug = $Child.CommandLine.Contains("--remote-debugging-port=$DebugPort")
    }
    $Own = [Diagnostics.Process]::GetCurrentProcess()
    $Type = [Imp.Token]::ElevationType($Own.Handle)
    $Lua = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System' -Name EnableLUA -ErrorAction SilentlyContinue).EnableLUA
    $Listen = [bool](Get-NetTCPConnection -State Listen -LocalPort $DebugPort -ErrorAction SilentlyContinue)
    $Owned = @(Get-OwnedWebViews $Process)
    $OwnedCount = $Owned.Count
    foreach ($Handle in $Owned) { $Handle.Dispose() }
    $RunnerIL = '0x{0:X}' -f [Imp.Token]::Rid($Own.Handle)
    $DesktopIL = '0x{0:X}' -f [Imp.Token]::Rid($Process.Handle)
    $BrowserIL = '0x{0:X}' -f $Rid
    Write-Host ("evidence[$Label]: elevated=$Elevated enableLUA=$Lua elevationType=$Type runnerSession=$($Own.SessionId) " +
        "desktopSession=$($Process.SessionId) runnerIL=$RunnerIL desktopIL=$DesktopIL browserChildOfApp=$([bool]$Child) " +
        "browserIL=$BrowserIL runtime=$Runtime launcherEnv=$LauncherEnv policy=$PolicyActive udfMatch=$Udf debugArgMatch=$Debug " +
        "ownedWebViews=$OwnedCount competingWebViews=$($All.Count - $OwnedCount) listener=$Listen")
    [pscustomobject]@{ HostHigh = [Imp.Token]::Rid($Process.Handle) -ge 0x3000 }
}

function Wait-DebugListener($Process, [int]$Seconds) {
    $Deadline = [DateTime]::UtcNow.AddSeconds($Seconds)
    do {
        $Listeners = @(Get-NetTCPConnection -State Listen -LocalPort $DebugPort -ErrorAction SilentlyContinue)
        if ($Listeners) { return $Listeners }
        if ($Process.HasExited) { throw 'Desktop exited while waiting for WebView2' }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $Deadline)
}

# Fallback for an elevated host app, per Microsoft's guidance to use the appropriate override flags:
# https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/security#for-an-elevated-host-app-use-appropriate-override-flags
# Executable-scoped HKLM policies (never wildcard) apply only on a disposable GitHub-hosted runner;
# an extra user, token or scheduled task would change the profile, session and integrity the
# production binary is meant to be tested in.
function Enable-WebViewPolicy {
    $script:PolicyActive = $true
    foreach ($Key in $PolicyKeys) {
        for ($Missing = $Key; !(Test-Path $Missing); $Missing = Split-Path $Missing) {
            $script:CreatedPolicyKeys += $Missing
        }
        if (!(Test-Path $Key)) { $null = New-Item $Key -Force }
    }
    Set-ItemProperty $PolicyKeys[0] -Name 'imp-desktop.exe' -Value $WebView
    Set-ItemProperty $PolicyKeys[1] -Name 'imp-desktop.exe' -Value $WebViewArgs
}

function Restore-WebViewPolicy {
    if (!$PolicyActive) { return }
    foreach ($Key in $PolicyKeys) {
        if (Test-Path $Key) {
            if ($null -ne (Get-Item $Key).GetValue('imp-desktop.exe')) { Remove-ItemProperty $Key -Name 'imp-desktop.exe' -ErrorAction Stop }
        }
        if ((Test-Path $Key) -and $null -ne (Get-Item $Key).GetValue('imp-desktop.exe')) { throw "Policy value was not removed: $Key" }
    }
    foreach ($Key in ($CreatedPolicyKeys | Sort-Object Length -Descending)) {
        if (!(Test-Path $Key)) { continue }
        $RegistryKey = Get-Item $Key
        if ($RegistryKey.ValueCount -or $RegistryKey.SubKeyCount) { throw "Refusing to remove a nonempty policy key: $Key" }
        Remove-Item $Key -ErrorAction Stop
    }
    $script:PolicyActive = $false
}

# Bounded wait for every fixture artifact: ports, the desktop, and WebView processes in the isolated profile.
function Wait-FixtureGone {
    $Deadline = [DateTime]::UtcNow.AddSeconds(10)
    do {
        $Ports = [Net.NetworkInformation.IPGlobalProperties]::GetIPGlobalProperties().GetActiveTcpListeners().Port
        $Left = @(Get-WebViewProcesses |
            Where-Object { $_.CommandLine.IndexOf($WebView, [StringComparison]::OrdinalIgnoreCase) -ge 0 })
        if (!($Ports | Where-Object { $_ -in 8787, 8788, 8789, $DebugPort }) -and !$Left -and
            !(Get-Process imp-desktop -ErrorAction SilentlyContinue)) { return }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $Deadline)
    throw 'Fixture listener, desktop or isolated WebView survived exit'
}

function Start-Desktop([string]$Log, [bool]$UseEnvironment, [ref]$Process, $ManagedFixture = $null, $ExternalRelay = $null) {
    if ($ManagedFixture) {
        $ExpectedPorts = if ($ManagedFixture.ListenerPorts) { $ManagedFixture.ListenerPorts } else { 8787, 8789 }
        $Listeners = @(Get-NetTCPConnection -State Listen -LocalPort 8787, 8788, 8789 -ErrorAction SilentlyContinue)
        if ($Listeners.Count -ne @($ExpectedPorts).Count -or
            ($ExpectedPorts | Where-Object { $_ -notin $Listeners.LocalPort }) -or
            ($Listeners | Where-Object { $_.LocalAddress -ne '127.0.0.1' -or $_.OwningProcess -ne $ManagedFixture.backendPid })) {
            throw 'The Managed fixture runtime ports do not match its owned loopback listeners'
        }
    } elseif ($ExternalRelay) {
        $Listeners = @(Get-NetTCPConnection -State Listen -LocalPort 8787, 8788, 8789 -ErrorAction SilentlyContinue)
        if ($Listeners.Count -ne 1 -or $Listeners[0].LocalPort -ne 8789 -or $Listeners[0].LocalAddress -ne '127.0.0.1' -or
            $Listeners[0].OwningProcess -ne $ExternalRelay.ListenerPid) {
            throw 'Only the external relay fixture may hold an Imp runtime port'
        }
    } else { Assert-RuntimePortsFree }
    try {
        if ($UseEnvironment) {
            $env:WEBVIEW2_USER_DATA_FOLDER = $WebView
            $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = $WebViewArgs
        }
        $Process.Value = Start-Process $Exe -PassThru -RedirectStandardError $Log
        # Record ownership before taking the handle or restoring the environment can fail.
        $null = $Process.Value.Handle
    } finally {
        if ($UseEnvironment) {
            Remove-Item Env:\WEBVIEW2_USER_DATA_FOLDER, Env:\WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
        }
    }
}

function Start-FixtureDesktop([string]$Log, [ref]$App, $ManagedFixture = $null, $ExternalRelay = $null) {
    # The caller's finally owns the process as soon as Start-Desktop assigns it.
    # Same-context env-only launch first; the policy is a hosted-CI-only fallback.
    Start-Desktop $Log ($CheckConnectionUi -and !$PolicyActive) $App $ManagedFixture $ExternalRelay
    if (!$CheckConnectionUi) { return }
    if (Wait-DebugListener $App.Value 15) {
        if (!$PolicyActive -and !$script:EvidenceShown) {
            $script:EvidenceShown = $true
            $null = Write-LaunchEvidence 'env-only' $App.Value $true
        }
        return
    }
    $Label = if ($PolicyActive) { 'policy' } else { 'env-only' }
    $Evidence = Write-LaunchEvidence $Label $App.Value (!$PolicyActive)
    $Fallback = !$PolicyActive -and $Elevated -and $env:IMP_ACCEPTANCE_RUNNER -eq 'github-hosted' -and $Evidence.HostHigh
    if (!$Fallback -or $ManagedFixture -or $ExternalRelay) { throw 'Expected a loopback WebView2 debugger; no supported fallback applies here' }
    Stop-FixtureDesktop $App.Value $Log
    if (!$App.Value.HasExited) { throw 'Installed desktop is still running after cleanup' }
    $App.Value = $null
    Wait-FixtureGone
    Enable-WebViewPolicy
    Start-Desktop $Log $false $App
    $Listening = Wait-DebugListener $App.Value 15
    $null = Write-LaunchEvidence 'policy' $App.Value $false
    if (!$Listening) { throw 'Expected a loopback WebView2 debugger after the executable-scoped policy launch' }
}

function Stop-FixtureDesktop($Process, [string]$Log) {
    # Descendant handles are captured while the parent links still exist, then waited on and, if
    # needed, stopped through those exact handles rather than by a possibly stale PID.
    $Owned = @()
    if ($CheckConnectionUi) {
        try { $Owned = @(Get-OwnedWebViews $Process) } catch {
            $script:FixtureCleanupFailed = $true
            Write-Warning 'Could not enumerate owned WebView2 processes; stopping the desktop through its captured handle' -WarningAction Continue
        }
    }
    try {
        if (!$Process.HasExited) { $Process.Kill() }
    } catch {
        Write-Warning 'Could not request desktop termination; checking its exit' -WarningAction Continue
    }
    try {
        if (!$Process.WaitForExit(10000)) { throw 'Desktop exit timeout' }
    } catch {
        $script:FixtureCleanupFailed = $true
        Write-Warning 'Could not verify installed desktop exit' -WarningAction Continue
    }
    $Deadline = [DateTime]::UtcNow.AddSeconds(10)
    foreach ($Child in $Owned) {
        try {
            $Remaining = [Math]::Max(0, ($Deadline - [DateTime]::UtcNow).TotalMilliseconds)
            if (!$Child.WaitForExit([int]$Remaining)) {
                Write-Warning 'An owned WebView2 process outlived the desktop; stopping it' -WarningAction Continue
                try { $Child.Kill() } catch { if (!$Child.HasExited) { throw } }
                if (!$Child.WaitForExit(1000)) { throw 'WebView2 exit timeout' }
            }
        } catch {
            $script:FixtureCleanupFailed = $true
            Write-Warning 'Could not verify owned WebView2 exit' -WarningAction Continue
        } finally {
            $Child.Dispose()
        }
    }
    Remove-Item $Log -ErrorAction SilentlyContinue
}

function Test-Descendant([int]$ProcessId, [int]$AncestorId) {
    for ($Depth = 0; $Depth -lt 4 -and $ProcessId; $Depth++) {
        if ($ProcessId -eq $AncestorId) { return $true }
        $ProcessId = (Get-CimInstance Win32_Process -Filter "ProcessId=$ProcessId").ParentProcessId
    }
    return $false
}

# A production relay on the forwarded port stands in for a player's own SSH tunnel. Imp must consume
# it as External and leave it running; only this harness ever stops it.
function Start-ExternalRelay {
    $Uv = (Get-Command uv.exe).Source
    $Logs = Join-Path $env:TEMP ('imp-external-relay-' + [guid]::NewGuid())
    $Relay = Start-Process -FilePath $Uv -WorkingDirectory (Split-Path $PSScriptRoot) -ArgumentList @(
        'run --locked --project services/relay python -m imp_relay --port 8789'
    ) -PassThru -RedirectStandardOutput "$Logs.out" -RedirectStandardError "$Logs.err"
    $null = $Relay.Handle
    $Fixture = [pscustomobject]@{ Process = $Relay; ListenerPid = 0; Logs = $Logs }
    $Deadline = [DateTime]::UtcNow.AddSeconds(60)
    do {
        $Listeners = @(Get-NetTCPConnection -State Listen -LocalPort 8789 -ErrorAction SilentlyContinue)
        if ($Listeners) {
            if ($Listeners.Count -ne 1 -or $Listeners[0].LocalAddress -ne '127.0.0.1' -or
                !(Test-Descendant $Listeners[0].OwningProcess $Relay.Id)) {
                throw 'Port 8789 is held by something other than the external relay fixture'
            }
            $Fixture.ListenerPid = [int]$Listeners[0].OwningProcess
            return $Fixture
        }
        if ($Relay.HasExited) { throw 'The external relay fixture exited before listening' }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $Deadline)
    throw 'The external relay fixture did not listen'
}

function Stop-ExternalRelay($Fixture) {
    try {
        if (!$Fixture.Process.HasExited) { $Fixture.Process.Kill($true) }
        if (!$Fixture.Process.WaitForExit(15000)) { throw 'External relay fixture exit timeout' }
    } finally {
        Remove-Item "$($Fixture.Logs).out", "$($Fixture.Logs).err" -ErrorAction SilentlyContinue
    }
}

function Assert-SingleNode([string]$Log) {
    if (@(Select-String -Path $Log -Pattern '^imp: owned node pid=').Count -ne 1) {
        throw 'The local node was restarted while connections changed'
    }
}

function Write-ConnectionUiFailureEvidence($Process) {
    $Evidence = [ordered]@{
        probe = 'failed'
        desktopLive = $null
        launcherEnv = !$PolicyActive
        policy = $PolicyActive
        foreground = $null
        window = $null
        windowWidth = $null
        windowHeight = $null
        clientWidth = $null
        clientHeight = $null
        dpi = $null
    }
    try {
        $Process.Refresh()
        $Evidence.desktopLive = !$Process.HasExited
        if (!('Imp.ConnectionUiWindow' -as [type])) {
            Add-Type -Namespace Imp -Name ConnectionUiWindow -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
public delegate bool EnumProc(IntPtr window, IntPtr parameter);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
[DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr window, out Rect rect);
[DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr window);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
[DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc callback, IntPtr parameter);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
// The first visible top-level window of exactly this process.
public static IntPtr FindWindow(uint processId) {
    IntPtr found = IntPtr.Zero;
    EnumWindows(delegate (IntPtr window, IntPtr parameter) {
        uint owner;
        GetWindowThreadProcessId(window, out owner);
        if (owner != processId || !IsWindowVisible(window)) return true;
        found = window;
        return false;
    }, IntPtr.Zero);
    return found;
}
'@
        }
        $Foreground = [Imp.ConnectionUiWindow]::GetForegroundWindow()
        [uint32]$OwnerPid = 0
        $Evidence.foreground = if ($Foreground -eq [IntPtr]::Zero) { 'none' }
        elseif ($Evidence.desktopLive -and
            [Imp.ConnectionUiWindow]::GetWindowThreadProcessId($Foreground, [ref]$OwnerPid) -ne 0 -and
            $OwnerPid -eq $Process.Id) { 'desktop' }
        else { 'other' }
        if ($Evidence.desktopLive) {
            $Window = [Imp.ConnectionUiWindow]::FindWindow([uint32]$Process.Id)
            $Evidence.window = $Window -ne [IntPtr]::Zero
            if ($Evidence.window) {
                $Rect = [Imp.ConnectionUiWindow+Rect]::new()
                if ([Imp.ConnectionUiWindow]::GetWindowRect($Window, [ref]$Rect)) {
                    $Evidence.windowWidth = $Rect.Right - $Rect.Left
                    $Evidence.windowHeight = $Rect.Bottom - $Rect.Top
                }
                if ([Imp.ConnectionUiWindow]::GetClientRect($Window, [ref]$Rect)) {
                    $Evidence.clientWidth = $Rect.Right - $Rect.Left
                    $Evidence.clientHeight = $Rect.Bottom - $Rect.Top
                }
                $Dpi = [Imp.ConnectionUiWindow]::GetDpiForWindow($Window)
                if ($Dpi) { $Evidence.dpi = $Dpi }
            }
        }
        $Evidence.probe = 'ok'
    } catch { }
    Write-Host "connection-ui-native-evidence: $($Evidence | ConvertTo-Json -Compress)"
}

function Invoke-ConnectionUi($Process, [string]$Phase, [int]$FixturePort = 0, [string]$ManagedFixtureDirectory) {
    $Listeners = @(Wait-DebugListener $Process 15)
    if (!$Listeners) { throw 'Expected a loopback WebView2 debugger' }
    foreach ($Listener in $Listeners) {
        $Owner = Get-CimInstance Win32_Process -Filter "ProcessId=$($Listener.OwningProcess)"
        if ($Listener.LocalAddress -notin '127.0.0.1', '::1' -or
            $Owner.Name -ne 'msedgewebview2.exe' -or
            $Owner.CommandLine.IndexOf($WebView, [StringComparison]::OrdinalIgnoreCase) -lt 0 -or
            $Owner.ParentProcessId -ne $Process.Id -or
            !$Owner.CommandLine.Contains("--remote-debugging-port=$DebugPort")) {
            throw 'Refusing to connect to a debugger outside the isolated Imp WebView'
        }
    }
    $Arguments = @((Join-Path $PSScriptRoot 'test-installed-connection.mjs'), $DebugPort, $Phase, $TunnelConfig, $FixturePort)
    if ($ScreenshotDirectory) { $Arguments += $ScreenshotDirectory }
    elseif ($ManagedFixtureDirectory) { $Arguments += '-' }
    if ($ManagedFixtureDirectory) { $Arguments += $ManagedFixtureDirectory, $Process.Id }
    if ($Phase -eq 'server-setup-capability') {
        $Arguments += '--server-archive-manifest', $ServerArchiveManifest
    }
    & $Node @Arguments
    if ($LASTEXITCODE) {
        if ($env:GITHUB_ACTIONS -eq 'true' -and $env:IMP_ACCEPTANCE_RUNNER -eq 'github-hosted') {
            try { Write-ConnectionUiFailureEvidence $Process } catch { }
        }
        throw [IO.InvalidDataException]::new("Installed connection UI phase failed: $Phase")
    }
}

function Assert-NoManagedRuntime([string]$Log) {
    if (Select-String -Path $Log -Pattern '^imp: owned (gateway|SSH) pid=' -Quiet) {
        throw 'Installed desktop started unexpected SSH or remote gateway processes'
    }
}

function Assert-OwnedNode([string]$Log) {
    $Deadline = [DateTime]::UtcNow.AddSeconds(20)
    do {
        $Owned = Select-String -Path $Log -Pattern '^imp: owned node pid=(\d+)' | Select-Object -Last 1
        $Listeners = Get-NetTCPConnection -State Listen -LocalPort 8787 -ErrorAction SilentlyContinue
        if ($Owned -and $Listeners.OwningProcess -contains [int]$Owned.Matches[0].Groups[1].Value) { return }
        Start-Sleep -Milliseconds 250
    } while ([DateTime]::UtcNow -lt $Deadline)
    throw 'Installed desktop did not own the local node listener'
}

function Test-InstalledManagedDiagnostic([int]$BlockedPort) {
    Wait-FixtureGone
    $Scratch = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP ('imp-managed-check-' + [guid]::NewGuid()))).FullName
    # OpenSSH's fixture requires an empty root. Start-Process creates its redirection files before Python starts.
    $Directory = (New-Item -ItemType Directory -Path (Join-Path $Scratch 'fixture')).FullName
    $ManifestPath = Join-Path $Directory 'manifest.json'
    $Log = Join-Path $Scratch 'desktop.log'
    $Fixture = $Desktop = $Manifest = $Observer = $Uv = $null
    $Passed = $false
    try {
        $Uv = (Get-Command uv.exe).Source
        $Fixture = Start-Process -FilePath $Uv -WorkingDirectory (Split-Path $PSScriptRoot) -ArgumentList @(
            'run --locked --project services/relay python -u scripts/test-managed-check.py installed',
            ('"{0}"' -f $Directory)
        ) -PassThru -RedirectStandardOutput (Join-Path $Scratch 'fixture.out') -RedirectStandardError (Join-Path $Scratch 'fixture.err')
        $Deadline = [DateTime]::UtcNow.AddSeconds(30)
        while (!(Test-Path $ManifestPath -PathType Leaf)) {
            if ($Fixture.HasExited -or [DateTime]::UtcNow -ge $Deadline) { throw 'The disposable SSH fixture did not become ready' }
            Start-Sleep -Milliseconds 100
        }
        $Manifest = Get-Content $ManifestPath -Raw | ConvertFrom-Json
        # The running Managed route adopts fixture A on :8789. The diagnostic must
        # reach fixture B on :8787 using native OpenSSH, never A or the blocked endpoint.
        [IO.File]::WriteAllText($TunnelConfig, (@{
            mode = 'managed'
            sshTarget = "ssh://imp-fixture@127.0.0.1:$BlockedPort"
        } | ConvertTo-Json))
        Start-FixtureDesktop $Log ([ref]$Desktop) $Manifest
        $Observer = Start-ThreadJob -ArgumentList $Desktop.Id, $Directory -ScriptBlock {
            param($DesktopId, $Directory)
            $ErrorActionPreference = 'Stop'
            $Filter = "ParentProcessId=$DesktopId AND Name='ssh.exe'"
            if (Get-CimInstance Win32_Process -Filter $Filter) { throw 'SSH child existed before checking' }
            [IO.File]::WriteAllText((Join-Path $Directory 'ssh-observer-ready'), '')
            foreach ($Check in 1..4) {
                $Request = Join-Path $Directory "ssh-check-$Check"
                while (!(Test-Path -LiteralPath $Request)) { Start-Sleep -Milliseconds 50 }
                $Candidates = @(Get-CimInstance Win32_Process -Filter $Filter)
                if ($Candidates.Count -ne 1) { throw 'Expected exactly one held desktop SSH child' }
                $Ssh = [Diagnostics.Process]::GetProcessById([int]$Candidates[0].ProcessId)
                try {
                    $null = $Ssh.Handle
                    if ([Math]::Abs(($Ssh.StartTime.ToUniversalTime() - $Candidates[0].CreationDate.ToUniversalTime()).TotalMilliseconds) -ge 1 -or
                        $Ssh.HasExited) { throw 'Held desktop SSH child identity changed' }
                    [IO.File]::WriteAllText("$Request.observed", '')
                    if (!$Ssh.WaitForExit(10000)) { throw 'The observed SSH child did not retire' }
                    [IO.File]::WriteAllText("$Request.retired", '')
                } finally { $Ssh.Dispose() }
            }
        }
        $Deadline = [DateTime]::UtcNow.AddSeconds(10)
        while (!(Test-Path -LiteralPath (Join-Path $Directory 'ssh-observer-ready'))) {
            if ($Observer.State -in 'Completed', 'Failed', 'Stopped' -or [DateTime]::UtcNow -ge $Deadline) {
                throw 'The desktop SSH child observer did not start'
            }
            Start-Sleep -Milliseconds 50
        }
        Invoke-ConnectionUi $Desktop 'managed-diagnostic' $BlockedPort $Directory
        if ($Desktop.HasExited) { throw 'Installed desktop exited during Managed diagnostic acceptance' }
        if (!(Wait-Job $Observer -Timeout 10) -or $Observer.State -ne 'Completed' -or
            (Get-CimInstance Win32_Process -Filter "ParentProcessId=$($Desktop.Id) AND Name='ssh.exe'")) {
            throw 'Could not verify diagnostic SSH child retirement before desktop exit'
        }
        Assert-NoManagedRuntime $Log
        if (Select-String -Path $Log -Pattern '^imp: owned node pid=' -Quiet) {
            throw 'Installed desktop started a node over the disposable SSH backend'
        }
        $Passed = $true
    } finally {
        $CleanupErrors = @()
        try {
            if ($Observer) { Remove-Job $Observer -Force }
        } catch { $CleanupErrors += 'Could not stop the desktop SSH child observer' }
        try {
            if ($Desktop) { Stop-FixtureDesktop $Desktop $Log }
        } catch { $CleanupErrors += 'Could not stop the installed diagnostic desktop' }
        try {
            if ($Fixture) {
                if (!$Fixture.HasExited) {
                    try {
                        [IO.File]::AppendAllText((Join-Path $Directory 'commands.log'), "stop`n")
                        if (!$Fixture.WaitForExit(15000)) { throw 'Fixture exit timeout' }
                    } finally {
                        if (!$Fixture.HasExited) { $Fixture.Kill($true) }
                    }
                }
                if ($Fixture.ExitCode -ne 0) { throw 'Fixture exit failure' }
            }
        } catch { $CleanupErrors += 'The disposable SSH fixture did not exit cleanly; profile restoration could not be verified' }
        if (!$Passed -and $Uv -and (!$Fixture -or $Fixture.HasExited)) {
            Push-Location (Split-Path $PSScriptRoot)
            try {
                & $Uv run --locked --project services/relay python scripts/test-managed-check.py startup-evidence $Directory 2>$null
                if ($LASTEXITCODE) { Write-Host 'Windows OpenSSH fixture startup evidence unavailable' }
            } catch { Write-Host 'Windows OpenSSH fixture startup evidence unavailable' }
            finally { Pop-Location }
        }
        try {
            if ($Manifest -and (Get-NetTCPConnection -State Listen -LocalPort $Manifest.port -ErrorAction SilentlyContinue)) {
                throw 'The disposable SSH listener survived fixture cleanup'
            }
            Wait-FixtureGone
        } catch { $CleanupErrors += 'A disposable fixture listener or process survived cleanup' }
        try {
            Remove-Item -LiteralPath $Scratch -Recurse -Force
        } catch { $CleanupErrors += 'Could not remove the disposable diagnostic fixtures' }
        foreach ($Message in $CleanupErrors) { Write-Warning $Message -WarningAction Continue }
        if ($CleanupErrors) { $script:FixtureCleanupFailed = $true }
        if ($Passed -and $CleanupErrors) { throw 'Installed Managed diagnostic cleanup failed' }
    }
}

function Test-InstalledManagedRoundTrip([int]$BlockedPort) {
    Wait-FixtureGone
    $Scratch = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP ('imp-managed-switch-' + [guid]::NewGuid()))).FullName
    $Directory = (New-Item -ItemType Directory -Path (Join-Path $Scratch 'fixture')).FullName
    $Ready = Join-Path $Directory 'ready.json'
    $Log = Join-Path $Scratch 'desktop.log'
    $Fixture = $Desktop = $Manifest = $null
    try {
        $Start = [Diagnostics.ProcessStartInfo]::new((Get-Command uv.exe).Source)
        $Start.WorkingDirectory = Split-Path $PSScriptRoot
        $Start.UseShellExecute = $false
        $Start.RedirectStandardInput = $true
        foreach ($Argument in 'run', '--locked', '--project', 'services/relay', 'python', '-u',
                'scripts/test-managed-switch.py', 'installed', $Directory) {
            $Start.ArgumentList.Add($Argument)
        }
        $Fixture = [Diagnostics.Process]::Start($Start)
        $Deadline = [DateTime]::UtcNow.AddSeconds(60)
        while (!(Test-Path -LiteralPath $Ready -PathType Leaf)) {
            if ($Fixture.HasExited -or [DateTime]::UtcNow -ge $Deadline) {
                throw 'The two disposable SSH targets did not become ready'
            }
            Start-Sleep -Milliseconds 100
        }
        $Manifest = Get-Content -LiteralPath $Ready -Raw | ConvertFrom-Json
        # The two isolated sshd processes forward to a fixture-owned loopback demultiplexer.
        # The independent desktop-owned node is verified in the separate Local/External scenario.
        $ExpectedListeners = @{ backendPid = [int]$Manifest.backendPid; ListenerPorts = @(8787) }
        Remove-Item -LiteralPath $TunnelConfig
        Start-FixtureDesktop $Log ([ref]$Desktop) $ExpectedListeners
        Invoke-ConnectionUi $Desktop 'managed-round-trip' $BlockedPort $Directory
        if ($Desktop.HasExited) { throw 'Installed desktop exited during the Managed round trip' }
        if (@(Select-String -Path $Log -Pattern '^imp: owned SSH pid=').Count -ne 5 -or
            (Get-CimInstance Win32_Process -Filter "ParentProcessId=$($Desktop.Id) AND Name='ssh.exe'") -or
            (Get-NetTCPConnection -State Listen -LocalPort 8789 -ErrorAction SilentlyContinue)) {
            throw 'The live transitions did not start and retire exactly their five owned SSH children'
        }
        if (Select-String -Path $Log -Pattern '^imp: owned (node|gateway) pid=' -Quiet) {
            throw 'The installed round trip replaced an independently owned service'
        }
    } finally {
        $CleanupErrors = @()
        try {
            if ($Desktop) { Stop-FixtureDesktop $Desktop $Log }
        } catch { $CleanupErrors += 'Could not stop the installed round-trip desktop' }
        try {
            if ($Fixture) {
                try {
                    $Fixture.StandardInput.Close()
                    if (!$Fixture.WaitForExit(15000) -or $Fixture.ExitCode -ne 0) {
                        throw 'SSH fixture cleanup failed'
                    }
                } finally {
                    if (!$Fixture.HasExited) {
                        $Fixture.Kill($true)
                        $null = $Fixture.WaitForExit(10000)
                    }
                    $Fixture.Dispose()
                }
            }
        } catch { $CleanupErrors += 'The disposable SSH targets did not exit cleanly' }
        try {
            if ($Manifest -and (Get-NetTCPConnection -State Listen -LocalPort $Manifest.a.port, $Manifest.b.port -ErrorAction SilentlyContinue)) {
                throw 'A disposable SSH target still listens'
            }
            Wait-FixtureGone
        } catch { $CleanupErrors += 'A disposable round-trip listener or process survived cleanup' }
        try {
            Remove-Item -LiteralPath $Scratch -Recurse -Force
        } catch { $CleanupErrors += 'Could not remove the disposable round-trip fixtures' }
        foreach ($Message in $CleanupErrors) { Write-Warning $Message -WarningAction Continue }
        if ($CleanupErrors) { $script:FixtureCleanupFailed = $true }
    }
}

$Completed = $false
$CodePhaseRan = $false
$FixtureCleanupFailed = $false
try {
$Setup = Start-Process (Resolve-Path $Installer).Path -ArgumentList '/S' -Wait -PassThru
if ($Setup.ExitCode) { throw "Installer exited with $($Setup.ExitCode)" }
# Separates packaging/layout regressions from runtime provisioning failures.
if (-not (Test-Helper $Bundle)) { throw "Installed Mudlet resource is incomplete: $Bundle" }

# Tauri builds the HUD window before the setup hook that provisions; its stderr says whether
# provisioning ran. Only the Mudlet helper lines are ever reported.
$StandardError = Join-Path $env:TEMP ('imp-first-launch-' + [guid]::NewGuid() + '.log')
$App = $null
try {
    Start-FixtureDesktop $StandardError ([ref]$App)
    $Started = [DateTime]::UtcNow
    $Ready = $false
    while ($true) {
        if ($App.HasExited) { throw ('Installed desktop exited with 0x{0:X8}' -f $App.ExitCode) }
        $Elapsed = ([DateTime]::UtcNow - $Started).TotalSeconds
        if (-not $Ready) { $Ready = Test-Provisioned }
        if ($Ready -and $Elapsed -ge $AliveSeconds) { break }
        if (-not $Ready -and $Elapsed -ge $ProvisionSeconds) {
            $Log = Get-Content $StandardError -ErrorAction SilentlyContinue | Where-Object { $_ -like 'imp: Mudlet helper*' }
            throw (@(
                    "Mudlet helper was not provisioned within $ProvisionSeconds s"
                    "installed bundle complete=$(Test-Helper $Bundle)"
                    "writable root exists=$(Test-Path $Root)"
                    "current.txt exists=$(Test-Path (Join-Path $Root 'current.txt'))"
                    "version directory exists=$(Test-Path $Provisioned)"
                    "staging directories=$((Get-Staging).Count)"
                    "desktop running=$(-not $App.HasExited)"
                    "provisioning log=$(if ($Log) { $Log -join ' | ' } else { '<none>' })"
                ) -join '; ')
        }
        Start-Sleep -Milliseconds 500
    }
    if (-not (Test-Provisioned)) { throw 'Provisioned Mudlet helper did not remain complete' }
    Assert-NoManagedRuntime $StandardError
    Assert-OwnedNode $StandardError
    if (Test-Path $TunnelConfig) { throw 'First launch unexpectedly wrote connection settings' }
    if ($CheckConnectionUi) { Invoke-ConnectionUi $App 'first' }
    if ($ServerArchiveManifest) { Invoke-ConnectionUi $App 'server-setup-capability' }
    if (Test-Path $TunnelConfig) { throw 'Deferring first-use setup wrote connection settings' }
    # Checked last so a crash during the final poll interval or the checks above still fails.
    if ($App.HasExited) { throw ('Installed desktop exited with 0x{0:X8}' -f $App.ExitCode) }
    Write-Output ("Installed desktop $Version provisioned the Mudlet helper and stayed alive for {0:N0} s." -f
        ([DateTime]::UtcNow - $Started).TotalSeconds)
} finally {
    if ($App) { Stop-FixtureDesktop $App $StandardError }
}
if (-not $App.HasExited) { throw 'Installed desktop is still running after cleanup' }

if ($CheckConnectionUi) {
    # Reserve, but never listen on, the fixture endpoint. Neither WSS nor SSH gets an external target.
    $Blocked = [Net.Sockets.Socket]::new([Net.Sockets.AddressFamily]::InterNetwork,
        [Net.Sockets.SocketType]::Stream, [Net.Sockets.ProtocolType]::Tcp)
    $Blocked.ExclusiveAddressUse = $true
    try {
        $Blocked.Bind([Net.IPEndPoint]::new([Net.IPAddress]::Loopback, 0))
        $Port = $Blocked.LocalEndPoint.Port
        $Invalid = '{"mode":'
        $FailedPhases = @()
        foreach ($Case in @(
                @{ Phase = 'deferred' },
                @{ Phase = 'local' },
                @{ Phase = 'server-setup-ui'; Config = @{ mode = 'local' } },
                @{ Phase = 'managed'; ExternalRelay = $true; Config = @{ mode = 'managed'; sshTarget = "ssh://imp-fixture@127.0.0.1:$Port" } },
                @{ Phase = 'managed-structured'; ExternalRelay = $true; Config = @{ mode = 'local' } },
                # A disk-only startup with a saved Managed login preserves the existing adoption behavior.
                @{ Phase = 'managed-restart'; ExternalRelay = $true; Config = @{
                    mode = 'managed'; sshDestination = @{ host = '127.0.0.1'; username = 'imp-fixture'; port = $Port }
                } },
                @{ Phase = 'external'; Config = @{ mode = 'external' } },
                @{ Phase = 'switch'; Config = @{ mode = 'local' }; ExternalRelay = $true },
                @{ Phase = 'direct'; Config = @{ mode = 'direct'; remoteUrl = "wss://127.0.0.1:$Port/state"; pairingToken = ('A' * 43) } },
                @{ Phase = 'code'; Config = @{ mode = 'local' } },
                @{ Phase = 'code-restart' },
                @{ Phase = 'legacy'; Config = @{} },
                @{ Phase = 'invalid' })) {
            if ($Case.Phase -eq 'server-setup-ui' -and !$ServerArchiveManifest) { continue }
            if ($Case.Phase -eq 'code-restart' -and $FailedPhases -contains 'code') { continue }
            if ($null -ne $Case.Config) {
                [IO.File]::WriteAllText($TunnelConfig, ($Case.Config | ConvertTo-Json))
            } elseif ($Case.Phase -eq 'invalid') {
                [IO.File]::WriteAllText($TunnelConfig, $Invalid)
            }
            # Allow the previous desktop's owned node and isolated WebView to exit before relaunch.
            Wait-FixtureGone
            $Log = Join-Path $env:TEMP ('imp-installed-' + [guid]::NewGuid() + '.log')
            $App = $null
            $Relay = $null
            try {
                if ($Case.ExternalRelay) { $Relay = Start-ExternalRelay }
                Start-FixtureDesktop $Log ([ref]$App) $null $Relay
                try {
                    if ($Case.Phase -like 'code*') { $script:CodePhaseRan = $true }
                    Invoke-ConnectionUi $App $Case.Phase $Port
                } catch [IO.InvalidDataException] {
                    # Local depends on deferral's save; code-restart depends on its save.
                    # Independent phases still report UI failures without absorbing launch or cleanup errors.
                    if ($Case.Phase -eq 'deferred') { throw }
                    $FailedPhases += $Case.Phase
                    continue
                }
                Assert-OwnedNode $Log
                # Live connection changes never restart the desktop's own node.
                Assert-SingleNode $Log
                if ($Relay -and @(Get-NetTCPConnection -State Listen -LocalPort 8789 -ErrorAction SilentlyContinue).OwningProcess -notcontains $Relay.ListenerPid) {
                    throw 'Switching connections stopped the external endpoint'
                }
                Assert-NoManagedRuntime $Log
                if ($Case.Phase -in 'managed', 'managed-restart' -and
                    !(Select-String -Path $Log -Pattern '^imp: using existing Imp relay on 127\.0\.0\.1:8789$' -Quiet)) {
                    throw 'Saved Managed startup did not adopt the independent relay'
                }
                switch ($Case.Phase) {
                    'deferred' {
                        if ((Get-Content $TunnelConfig -Raw | ConvertFrom-Json).mode -ne 'local') {
                            throw 'Installed UI did not save the selected local route'
                        }
                    }
                    'code' {
                        $Saved = Get-Content $TunnelConfig -Raw | ConvertFrom-Json
                        if ($Saved.mode -ne 'direct' -or $Saved.remoteUrl -ne "wss://127.0.0.1:$Port/state" -or
                            $Saved.pairingToken -notmatch '^[A-Za-z0-9_-]{43}$') {
                            throw 'Installed UI did not save the pasted synthetic connection code as Direct'
                        }
                    }
                    { $_ -in 'direct', 'code-restart' } {
                        $Saved = Get-Content $TunnelConfig -Raw | ConvertFrom-Json
                        if ($Saved.mode -ne 'local' -or $Saved.pairingToken -or $Saved.remoteUrl) {
                            throw 'Confirmed mode switch did not remove the synthetic Direct credentials'
                        }
                    }
                    'invalid' {
                        if ([IO.File]::ReadAllText($TunnelConfig) -cne $Invalid) {
                            throw 'Invalid settings were overwritten'
                        }
                    }
                }
            } finally {
                if ($App) { Stop-FixtureDesktop $App $Log }
                if ($Relay) { Stop-ExternalRelay $Relay }
            }
            if (!$App.HasExited) { throw 'Installed desktop is still running after cleanup' }
        }
        if ($FailedPhases) { throw "Installed connection UI assertions failed: $($FailedPhases -join ', ')" }
        if ($CheckManagedDiagnostic) {
            Test-InstalledManagedDiagnostic $Port
            Test-InstalledManagedRoundTrip $Port
        }
    } finally {
        $Blocked.Dispose()
    }
}
$Completed = $true
} finally {
    $CleanupErrors = @()
    if ($FixtureCleanupFailed) { $CleanupErrors += 'Could not verify all owned fixture processes exited' }
    if ($CheckConnectionUi) {
        try { Restore-WebViewPolicy } catch { $CleanupErrors += "WebView2 policy cleanup failed: $($_.Exception.Message)" }
        # Only code phases on a disposable hosted runner (or explicit consent) ever touch the clipboard.
        if ($CodePhaseRan -and (($env:GITHUB_ACTIONS -eq 'true' -and $env:IMP_ACCEPTANCE_RUNNER -eq 'github-hosted') -or $env:IMP_DISPOSABLE_PLAYTEST -eq '1')) {
            try { Add-Type -AssemblyName System.Windows.Forms; [Windows.Forms.Clipboard]::Clear() } catch { $CleanupErrors += 'Synthetic clipboard cleanup failed' }
        }
        try { Wait-FixtureGone } catch { $CleanupErrors += $_.Exception.Message }
    }
    foreach ($Message in $CleanupErrors) { Write-Error $Message -ErrorAction Continue }
    # Throwing here would replace the original failure, so only surface cleanup errors after success.
    if ($CleanupErrors -and $Completed) { throw 'Acceptance cleanup failed' }
    if ($CheckConnectionUi -and !$CleanupErrors) { Write-Host 'Cleanup verified: no fixture listener or desktop remains; temporary WebView policy removed.' }
}
