# Builds the language-model engine (llama.cpp plus Kontho's bridge) into src-tauri/llm.
# Needs: Visual Studio C++ tools, CMake, Ninja, Vulkan SDK. Only needed again when vendor/ changes.
param([int]$Jobs = [Math]::Max(2, [Environment]::ProcessorCount / 2))
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
cmd /c "`"$vs\VC\Auxiliary\Build\vcvars64.bat`" >nul && set" | ForEach-Object { if ($_ -match '^([^=]+)=(.*)$') { Set-Item "env:$($Matches[1])" $Matches[2] } }
$b = "$root\src-tauri\target\llm"
cmake -G Ninja -S "$root\vendor\kontho-llm" -B $b -DCMAKE_BUILD_TYPE=Release -DCMAKE_C_COMPILER=cl -DCMAKE_CXX_COMPILER=cl; if ($LASTEXITCODE) { exit 1 }
cmake --build $b --target kontho_llm ggml-cpu-x64 ggml-cpu-sse42 ggml-cpu-sandybridge ggml-cpu-haswell ggml-cpu-alderlake ggml-cpu-skylakex ggml-cpu-icelake ggml-vulkan -j $Jobs; if ($LASTEXITCODE) { exit 1 }
$out = "$root\src-tauri\llm"; New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem "$b\bin" -Recurse -Include kontho_llm.dll, llama.dll, ggml*.dll -Exclude *cannonlake*, *cascadelake* | Copy-Item -Destination $out -Force
$crt = Get-ChildItem "$vs\VC\Redist\MSVC\*\x64\Microsoft.VC143.CRT" | Sort-Object FullName | Select-Object -Last 1
'msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll' | ForEach-Object { Copy-Item "$crt\$_" $out -Force }
Get-ChildItem $out | Select-Object Name, @{n = 'MB'; e = { [Math]::Round($_.Length / 1MB, 1) } }
