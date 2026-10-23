param(
    [Parameter(Mandatory=$true)][string]$ProfileDirectory,
    [Parameter(Mandatory=$true)][string]$ExtensionDirectory,
    [int]$DebugPort=9231
)
$ErrorActionPreference='Stop'
$executable=(Get-Item 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\msedge.exe').GetValue('')
if (-not (Test-Path $executable)) {throw 'Edge executable is unavailable'}
# A dedicated development profile; never enables debugging in the user's daily profile.
$arguments=@(
    ('--user-data-dir="'+$ProfileDirectory+'"'),
    ('--load-extension="'+$ExtensionDirectory+'"'),
    ('--disable-extensions-except="'+$ExtensionDirectory+'"'),
    "--remote-debugging-port=$DebugPort",
    '--enable-unsafe-extension-debugging',
    '--no-first-run',
    '--no-default-browser-check',
    'about:blank'
)
$process=Start-Process -FilePath $executable -ArgumentList $arguments -PassThru
Write-Output $process.Id
