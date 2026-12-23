# Nouveautés d'une version, telles que Pulse les affiche : une ligne par point. Échoue si elles manquent.
param([Parameter(Mandatory)][string]$version)
$part = (Get-Content "$PSScriptRoot/../NOUVEAUTES.md" -Raw -Encoding UTF8) -split '(?m)^## ' | Where-Object { $_.StartsWith("$version | ") } | Select-Object -First 1
$points = $part -split "`r?`n" | Where-Object { $_.StartsWith("- ") }
if (-not $points) { throw "Nouveautés de la $version absentes de NOUVEAUTES.md" }
$points
