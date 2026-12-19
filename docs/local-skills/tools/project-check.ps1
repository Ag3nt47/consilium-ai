# project-check: what kind of project this folder holds and the commands that build and test it.
# Changes nothing. Usage: & "...\project-check.ps1"
$script:found = $false
function Say($kind, $build, $test, $one) {
  $script:found = $true
  $kind; "  build: $build"; "  test:  $test"
  if ($one) { "  one test: $one" }
}
if (Test-Path Cargo.toml) { Say "Rust (Cargo.toml)" "cargo check" "cargo test" "cargo test NAME" }
if (Test-Path package.json) {
  $runner = "npm"
  if (Test-Path pnpm-lock.yaml) { $runner = "pnpm" }
  if (Test-Path yarn.lock) { $runner = "yarn" }
  if (Test-Path bun.lockb) { $runner = "bun" }
  Say "JavaScript or TypeScript (package.json, $runner)" "$runner run build" "$runner test" ""
  if (-not (Test-Path node_modules)) { "  packages are not installed yet: $runner install" }
  try {
    $scripts = (Get-Content -Raw package.json | ConvertFrom-Json).scripts
    if ($scripts) {
      "  scripts in package.json:"
      $scripts.PSObject.Properties | Select-Object -First 25 | ForEach-Object {
        $value = "$($_.Value)"; if ($value.Length -gt 90) { $value = $value.Substring(0, 90) }
        "    $($_.Name): $value"
      }
    }
  } catch { }
  if (Test-Path tsconfig.json) { "  type check only: npx tsc --noEmit" }
}
if ((Test-Path pyproject.toml) -or (Test-Path setup.py) -or (Test-Path requirements.txt) -or (Test-Path pytest.ini)) {
  $py = "python"; if (Get-Command py -ErrorAction SilentlyContinue) { $py = "py" }
  Say "Python" "$py -m compileall -q ." "$py -m pytest -q" "$py -m pytest -q tests/test_x.py::test_name"
  if ((Test-Path .venv) -or (Test-Path venv)) { "  a virtual environment is here: use its python" }
}
if (Test-Path go.mod) { Say "Go (go.mod)" "go build ./..." "go test ./..." "go test ./pkg -run TestName" }
if (Test-Path pom.xml) { Say "Java (Maven)" "mvn -q compile" "mvn -q test" "mvn -q test -Dtest=ClassName" }
if ((Test-Path build.gradle) -or (Test-Path build.gradle.kts)) { Say "Java or Kotlin (Gradle)" ".\gradlew build -x test" ".\gradlew test" ".\gradlew test --tests ClassName" }
if (@(Get-ChildItem -Path . -File | Where-Object { $_.Extension -eq ".sln" -or $_.Extension -eq ".csproj" }).Count -gt 0) { Say ".NET" "dotnet build" "dotnet test" "dotnet test --filter Name" }
if (Test-Path CMakeLists.txt) { Say "C or C++ (CMake)" "cmake -S . -B build; cmake --build build" "ctest --test-dir build" "" }
if (Test-Path Makefile) { Say "Makefile" "make" "make test" "" }
if (-not $script:found) { "No known project file here (Cargo.toml, package.json, pyproject.toml, go.mod, pom.xml, Makefile). Is this the project folder? $((Get-Location).Path)" }
if (Test-Path .github\workflows) {
  "GitHub checks that run on a push: " + ((Get-ChildItem .github\workflows | Select-Object -First 8 | ForEach-Object { $_.Name }) -join " ")
}
foreach ($doc in "README.md", "CONTRIBUTING.md", "AGENTS.md", "CLAUDE.md", "CONSILIUM.md") {
  if (Test-Path $doc) { "Read for this project's own rules: $doc" }
}
exit 0
