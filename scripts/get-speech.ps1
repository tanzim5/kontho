# Fetches the speech models that ship inside the installer (English and Bengali) into src-tauri/speech, checked against catalog.json.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$c = Get-Content "$root/src-tauri/src/catalog.json" -Raw -Encoding utf8 | ConvertFrom-Json
$out = "$root/src-tauri/speech"; New-Item -ItemType Directory -Force $out | Out-Null
foreach ($f in @($c.support) + @($c.packs | Where-Object id -in 'en-es-it-pt', 'bn')) {
    $to = Join-Path $out ($f.file -replace '\.gz$'); if (Test-Path $to) { continue }
    $gz = [IO.Path]::GetTempFileName()
    try {
        Invoke-WebRequest "$($c.base)$($f.file)" -OutFile $gz
        if ((Get-FileHash $gz -Algorithm SHA256).Hash -ne $f.sha256) { throw "$($f.file) arrived damaged" }
        $in = [IO.Compression.GZipStream]::new([IO.File]::OpenRead($gz), [IO.Compression.CompressionMode]::Decompress)
        $o = [IO.File]::Create("$to.part"); $in.CopyTo($o); $o.Dispose(); $in.Dispose(); Move-Item "$to.part" $to
    } finally { Remove-Item $gz }
}
Get-ChildItem $out | Select-Object Name, Length
