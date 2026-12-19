# Calculators and generators that need no internet

Exact arithmetic, dates, hashes, ids, encodings, JSON, regex tests and sample data from one command.
Keywords: calculate, calculator, math, sum, percent, convert, date, time, hash, sha, uuid, id, base64, encode, decode, json, regex, random, generate, generator, sample data, hex, binary

Never do arithmetic in your head: a small model gets long numbers wrong. Run it.

## Arithmetic

```bash
python3 -c "print(1234.5 * 0.0825); print(2**64); print(round(17/3, 4)); print(divmod(1000, 7))"
```

```powershell
[math]::Round(1234.5 * 0.0825, 4); [bigint]::Pow(2, 64); [math]::Sqrt(2)
```

No Python? `echo "scale=4; 17/3" | bc` or `node -e "console.log(17/3)"`.

## Sizes, bases, percentages

```bash
python3 -c "print(hex(255), bin(10), int('ff', 16), int('1010', 2)); print(f'{5368709120/2**30:.2f} GiB'); print(f'{45/120:.1%}')"
```

```powershell
'{0:X}' -f 255; [Convert]::ToString(10, 2); [Convert]::ToInt32('ff', 16); '{0:N2} GiB' -f (5368709120 / 1GB)
```

## Dates and times

```bash
python3 -c "import datetime as d; n=d.datetime.now(d.timezone.utc); print(n.isoformat()); print((d.date(2027,1,1)-d.date.today()).days, 'days'); print(int(n.timestamp()))"
```

```powershell
(Get-Date).ToUniversalTime().ToString('o'); (New-TimeSpan -End '2027-01-01').Days; [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
```

## Ids, hashes, encodings

```bash
python3 -c "import uuid; print(uuid.uuid4())"
sha256sum path/to/file            # macOS: shasum -a 256 path/to/file
printf 'hello' | base64           # decode: printf 'aGVsbG8=' | base64 --decode
python3 -c "import urllib.parse as u; print(u.quote('a b&c'))"
```

```powershell
[guid]::NewGuid().ToString()
(Get-FileHash path\to\file -Algorithm SHA256).Hash
[Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes('hello'))
[uri]::EscapeDataString('a b&c')
```

## JSON

```bash
python3 -m json.tool data.json | head -40          # check it parses, and pretty-print
python3 -c "import json; d=json.load(open('data.json')); print(list(d)[:10])"
```

```powershell
$d = Get-Content data.json -Raw | ConvertFrom-Json; $d | ConvertTo-Json -Depth 6
```

## Try a regular expression before using it in code

```bash
python3 -c "import re; print(re.findall(r'(\d+)-(\d+)', 'pages 12-18 and 20-25'))"
```

```powershell
[regex]::Matches('pages 12-18 and 20-25', '(\d+)-(\d+)') | ForEach-Object Value
```

## Sample data for tests

```bash
python3 -c "import random, json; random.seed(1); print(json.dumps([{'id': i, 'score': random.randint(0, 100)} for i in range(5)]))"
```

```powershell
1..5 | ForEach-Object { [pscustomobject]@{ id = $_; score = Get-Random -Maximum 101 -SetSeed $_ } } | ConvertTo-Json
```

A fixed seed gives the same data on every run, which is what a test needs.

## Count things

```bash
wc -l src/*.rs | tail -1                       # lines of code
grep -rc "TODO" src | grep -v ":0"             # TODOs per file
```

```powershell
(Get-ChildItem src -Recurse -File | Get-Content | Measure-Object -Line).Lines
```
