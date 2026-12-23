param(
    [string]$LocalData,
    [string]$RemoveData,
    [string]$BackupPattern,
    [string]$Notice
)

$ErrorActionPreference = 'Stop'

function Get-PlainItem([string]$Path) {
    $Item = Get-Item -LiteralPath $Path -Force -ErrorAction SilentlyContinue
    if ($Item -and -not ($Item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        $Item
    }
}

function Get-MovedDataPath([string]$DefaultData) {
    $Pointer = Get-PlainItem (Join-Path $DefaultData 'settings-location.json')
    if (-not $Pointer -or $Pointer.PSIsContainer -or $Pointer.Length -gt 65536) {
        return
    }
    try {
        $Json = [IO.File]::ReadAllText($Pointer.FullName)
        $Location = (ConvertFrom-Json ('{"location":' + $Json + '}') -ErrorAction Stop).location
        $Path = if ($Location -is [string]) { $Location } else { $Location.root }
        if ($Path -is [string] -and [IO.Path]::IsPathRooted($Path) -and
            [IO.Path]::GetFullPath($Path).TrimEnd('\') -ine $DefaultData) {
            $Path
        }
    } catch {
        return
    }
}

function Remove-RestoreBackups([string]$DefaultData, [string]$Pattern) {
    Get-ChildItem -LiteralPath $DefaultData -File -Force | Where-Object {
        $_.Name -clike $Pattern -and -not ($_.Attributes -band [IO.FileAttributes]::ReparsePoint)
    } | ForEach-Object {
        Remove-Item -LiteralPath $_.FullName -Force
    }
}

$DefaultData = Join-Path (Join-Path $LocalData 'HannyaStudio') 'Casterwall'
$MovedPath = Get-MovedDataPath $DefaultData
if ($MovedPath) {
    Add-Type -AssemblyName System.Windows.Forms
    [void][Windows.Forms.MessageBox]::Show("$Notice`r`n`r`n$MovedPath", 'CasterWall')
}
if ($RemoveData -eq '1') {
    $Ancestors = [Collections.Generic.Stack[string]]::new()
    for ($Directory = [IO.DirectoryInfo]::new($DefaultData); $Directory; $Directory = $Directory.Parent) {
        $Ancestors.Push($Directory.FullName)
    }
    foreach ($Directory in $Ancestors) {
        $Item = Get-PlainItem $Directory
        if (-not $Item -or -not $Item.PSIsContainer) {
            exit
        }
    }
    Remove-RestoreBackups $DefaultData $BackupPattern
}
