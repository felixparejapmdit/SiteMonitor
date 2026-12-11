# A disposable SiteMonitor for trying first-time setup, isolated from your real
# one: its own database (sitemonitor_scratch), port (8739), uploads, encryption
# key and setup code, all under data\scratch\ (never committed). Your normal
# database (sitemonitor), data\uploads and data\keys are never touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\scratch-windows.ps1            # start (creates it the first time)
#   powershell -ExecutionPolicy Bypass -File scripts\scratch-windows.ps1 -Stop      # stop it
#   powershell -ExecutionPolicy Bypass -File scripts\scratch-windows.ps1 -Recreate  # wipe it and start again (asks first)
#
# Then open http://localhost:8739 and create the first administrator with the
# code in data\scratch\setup-code.txt. Nothing creates an account for you.
param([switch]$Stop, [switch]$Recreate)
$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
$pg = if ($env:SITEMONITOR_PG_BIN) { $env:SITEMONITOR_PG_BIN } else { "$env:USERPROFILE\tools\pgsql\bin" }
$pgData = if ($env:SITEMONITOR_PG_DATA) { $env:SITEMONITOR_PG_DATA } else { "$env:USERPROFILE\tools\sitemonitor-pgdata" }
# Fixed on purpose: this script can only ever create or drop this one database.
$db = "sitemonitor_scratch"
$marker = "sitemonitor-scratch: disposable test installation, safe to recreate"
# The address and password come from DATABASE_URL in .env (never written in this file, O-47).
$envUrl = (Get-Content (Join-Path $root ".env") -ErrorAction SilentlyContinue | Where-Object { $_ -match '^\s*DATABASE_URL=' } | Select-Object -First 1) -replace '^\s*DATABASE_URL=', ''
if (-not $envUrl) { throw "Set DATABASE_URL in .env first (copy .env.example)." }
$server = $envUrl.Trim() -replace '/[^/]*$', ''
$port = 8739
$dir = Join-Path $root "data\scratch"
$exe = Join-Path $root "target\release\backend.exe"
$copy = Join-Path $dir "backend.exe"

function Invoke-Sql([string]$database, [string]$sql) {
    $out = & "$pg\psql.exe" "$server/$database" -v ON_ERROR_STOP=1 -Atqc $sql
    if ($LASTEXITCODE -ne 0) { throw "PostgreSQL refused: $sql" }
    return ($out | Out-String).Trim()
}

# The scratch server: whatever listens on its port, only if it runs from data\scratch.
function Get-ScratchServer {
    $listen = Get-NetTCPConnection -State Listen -LocalPort $port -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $listen) { return $null }
    $proc = Get-Process -Id $listen.OwningProcess -ErrorAction SilentlyContinue
    if ($proc -and $proc.Path -and ($proc.Path -ieq $copy)) { return $proc }
    throw "Port $port is used by another program ($($proc.Path)). Close it and try again."
}

function Stop-ScratchServer {
    $proc = Get-ScratchServer
    if ($proc) {
        Stop-Process -Id $proc.Id -Force
        Start-Sleep -Seconds 1
        Write-Host "Stopped the scratch SiteMonitor."
    }
}

if ($Stop) {
    Stop-ScratchServer
    exit 0
}

# PostgreSQL (the same one start-windows.ps1 uses).
& "$pg\pg_ctl.exe" -D $pgData status *> $null
if ($LASTEXITCODE -ne 0) {
    Write-Host "Starting PostgreSQL on port 54329..."
    Start-Process -FilePath "$pg\pg_ctl.exe" -ArgumentList @('-D', "`"$pgData`"", '-l', "`"$pgData\..\sitemonitor-pg.log`"", 'start') -WindowStyle Hidden
    Start-Sleep -Seconds 4
}

$exists = (Invoke-Sql "postgres" "SELECT count(*) FROM pg_database WHERE datname = '$db'") -eq "1"
$proven = $exists -and ((Invoke-Sql "postgres" "SELECT coalesce(shobj_description(oid, 'pg_database'), '') FROM pg_database WHERE datname = '$db'") -eq $marker)
if ($exists -and -not $proven) {
    throw "A database named $db exists but wasn't made by this script, so it is left alone. Rename or remove it yourself."
}

if ($Recreate) {
    if ($env:SITEMONITOR_PRODUCTION -in @("1", "true", "TRUE", "True")) { throw "Refused: SITEMONITOR_PRODUCTION is set. This script is for local testing only." }
    Write-Host "This deletes the scratch installation: database $db and everything in $dir."
    Write-Host "Your normal SiteMonitor database and files are not touched."
    $answer = Read-Host "Type RECREATE to continue"
    if ($answer -cne "RECREATE") { throw "Not confirmed; nothing was changed." }
    Stop-ScratchServer
    if ($exists) { Invoke-Sql "postgres" "DROP DATABASE $db WITH (FORCE)" | Out-Null }
    if (Test-Path $dir) { Remove-Item -Recurse -Force $dir }
    $exists = $false
    Write-Host "Removed the scratch installation."
}

if (-not $exists) {
    Invoke-Sql "postgres" "CREATE DATABASE $db OWNER sitemonitor" | Out-Null
    Invoke-Sql "postgres" "COMMENT ON DATABASE $db IS '$marker'" | Out-Null
    Write-Host "Created the empty database $db."
}

# The app must include first-time setup; an older build would not.
$web = Join-Path $root "target\dx\frontend\release\web\public\index.html"
if (-not (Test-Path $exe) -or -not (Test-Path $web)) { throw "No build yet. Run: node scripts\build.mjs   (then run this script again)" }
$built = @((Get-Item $exe).LastWriteTime, (Get-Item $web).LastWriteTime) | Sort-Object | Select-Object -First 1
$newest = Get-ChildItem -Recurse -File (Join-Path $root "backend\src"), (Join-Path $root "shared\src"), (Join-Path $root "frontend\src") | Sort-Object LastWriteTime -Descending | Select-Object -First 1
if ($newest.LastWriteTime -gt $built) {
    throw "The build is older than the source ($($newest.Name)). Stop SiteMonitor if it is running, run: node scripts\build.mjs   then run this script again."
}

if (Get-ScratchServer) {
    Write-Host "The scratch SiteMonitor is already running at http://localhost:$port"
} else {
    New-Item -ItemType Directory -Force (Join-Path $dir "uploads"), (Join-Path $dir "keys") | Out-Null
    # Runs from its own copy, so rebuilding the main app is never blocked by it.
    Copy-Item -Force $exe $copy
    $env:DATABASE_URL = "$server/$db"
    $env:PORT = "$port"
    $env:UPLOAD_DIR = Join-Path $dir "uploads"
    $env:DATA_KEY_FILE = Join-Path $dir "keys\personnel.key"
    $env:SITEMONITOR_DEMO = "0"
    Remove-Item Env:SITEMONITOR_PRODUCTION, Env:SITEMONITOR_DATA_KEY, Env:SITEMONITOR_ADMIN_PASSWORD -ErrorAction SilentlyContinue
    Start-Process -FilePath $copy -WorkingDirectory $root -WindowStyle Hidden `
        -RedirectStandardOutput (Join-Path $dir "backend.log") `
        -RedirectStandardError (Join-Path $dir "backend.err.log")
    $up = $false
    foreach ($i in 1..60) {
        Start-Sleep -Seconds 1
        try { Invoke-WebRequest -UseBasicParsing "http://localhost:$port/api/health" | Out-Null; $up = $true; break } catch { }
    }
    if (-not $up) { throw "The scratch SiteMonitor didn't start. See $dir\backend.err.log" }
}

Write-Host ""
Write-Host "Scratch SiteMonitor: http://localhost:$port"
if (Test-Path (Join-Path $dir "setup-code.txt")) {
    Write-Host "First-time setup is waiting. The one-time setup code is in:"
    Write-Host "  $(Join-Path $dir 'setup-code.txt')"
    Write-Host "(it works once and lasts an hour; reopening the page after that writes a new one)"
} else {
    Write-Host "Setup is done here; sign in with the administrator you created. Start over with -Recreate."
}
