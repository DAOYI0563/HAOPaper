param(
    [Parameter(Mandatory=$true)][string]$Executable,
    [Parameter(Mandatory=$true)][string]$DataDirectory,
    [int]$DebugPort=9227
)
$ErrorActionPreference='Stop'
# Only this test application's WebView2 receives a debugger; the user's default browser is untouched.
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$DebugPort"
$process=Start-Process -FilePath $Executable -ArgumentList @('--data-dir', ('"'+$DataDirectory+'"')) -PassThru
Write-Output $process.Id
