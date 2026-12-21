#!/bin/bash
# project-check: what kind of project this folder holds and the commands that build and test it.
# Changes nothing. Usage: bash project-check.sh
found=0
say() { found=1; echo "$1"; echo "  build: $2"; echo "  test:  $3"; [ -n "$4" ] && echo "  one test: $4"; }
[ -f Cargo.toml ] && say "Rust (Cargo.toml)" "cargo check" "cargo test" "cargo test NAME"
if [ -f package.json ]; then
  runner=npm
  [ -f pnpm-lock.yaml ] && runner=pnpm
  [ -f yarn.lock ] && runner=yarn
  [ -f bun.lockb ] && runner=bun
  say "JavaScript or TypeScript (package.json, $runner)" "$runner run build" "$runner test" ""
  [ -d node_modules ] || echo "  packages are not installed yet: $runner install"
  if command -v node >/dev/null 2>&1; then
    echo "  scripts in package.json:"
    node -e 'const s=require("./package.json").scripts||{};for(const k of Object.keys(s).slice(0,25))console.log("    "+k+": "+String(s[k]).slice(0,90))' 2>/dev/null
  fi
  [ -f tsconfig.json ] && echo "  type check only: npx tsc --noEmit"
fi
if [ -f pyproject.toml ] || [ -f setup.py ] || [ -f requirements.txt ] || [ -f pytest.ini ]; then
  py=python3; command -v python3 >/dev/null 2>&1 || py=python
  say "Python" "$py -m compileall -q ." "$py -m pytest -q" "$py -m pytest -q tests/test_x.py::test_name"
  if [ -d .venv ] || [ -d venv ]; then echo "  a virtual environment is here: use its python"; fi
fi
[ -f go.mod ] && say "Go (go.mod)" "go build ./..." "go test ./..." "go test ./pkg -run TestName"
[ -f pom.xml ] && say "Java (Maven)" "mvn -q compile" "mvn -q test" "mvn -q test -Dtest=ClassName"
if [ -f build.gradle ] || [ -f build.gradle.kts ]; then say "Java or Kotlin (Gradle)" "./gradlew build -x test" "./gradlew test" "./gradlew test --tests ClassName"; fi
if ls ./*.sln ./*.csproj >/dev/null 2>&1; then say ".NET" "dotnet build" "dotnet test" "dotnet test --filter Name"; fi
[ -f CMakeLists.txt ] && say "C or C++ (CMake)" "cmake -S . -B build && cmake --build build" "ctest --test-dir build" ""
if [ -f Makefile ] || [ -f makefile ]; then
  say "Makefile" "make" "make test" ""
  echo "  targets: $(grep -E '^[A-Za-z0-9_.-]+:' Makefile makefile 2>/dev/null | sed -E 's/^[^:]*:?([A-Za-z0-9_.-]+):.*/\1/' | sort -u | head -15 | tr '\n' ' ')"
fi
[ "$found" = 0 ] && echo "No known project file here (Cargo.toml, package.json, pyproject.toml, go.mod, pom.xml, Makefile). Is this the project folder? $(pwd)"
if [ -d .github/workflows ]; then
  echo "GitHub checks that run on a push: $(ls .github/workflows 2>/dev/null | head -8 | tr '\n' ' ')"
fi
for doc in README.md CONTRIBUTING.md AGENTS.md CLAUDE.md CONSILIUM.md; do
  [ -f "$doc" ] && echo "Read for this project's own rules: $doc"
done
exit 0
