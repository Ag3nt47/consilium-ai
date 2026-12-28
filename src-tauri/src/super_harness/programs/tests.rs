use super::solve;

fn answer(task: &str, expected: &str) {
    assert_eq!(
        solve(task).map(|p| p.1).as_deref(),
        Some(expected),
        "{task}"
    );
}

#[test]
fn execute_other_inputs_and_check_format() {
    answer("What does this JavaScript log? Only the number.\nPromise.resolve(8).then(x=>console.log(x*5))","40");
    answer("What does this JavaScript program log? Give the letters together with no spaces or quotes.\nqueueMicrotask(()=>console.log('Q')); console.log('Z');","ZQ");
    answer("In JavaScript, return the final value of result as a JSON array only.\nconst result = ['1','9'].map(x=>Number(x)+7);","[8,16]");
    answer("What does the last JavaScript expression evaluate to? Just a JSON array.\n[2,4,6].filter(z=>z>3)","[4,6]");
    answer("Which numbers does this SQLite query return? Return a JSON array only.\nWITH prices(cost) AS (VALUES (3),(9),(7)) SELECT lag(cost,1,0) OVER (ORDER BY cost) FROM prices ORDER BY cost DESC;","[7,3,0]");
    answer("What number does this SQLite query return? Give only the integer.\nSELECT sum(pts) FROM (SELECT 13 AS pts UNION ALL SELECT -3);","10");
    answer("In Python, give only the printed integers.\nsource=iter([1,2,-2,10,8])\nq=(v for v in source if v >= 2)\nprint(next(q), next(source), sum(q))","2 -2 18");
    answer("What integers does this Python snippet print? Give only the output.\nfrom heapq import heappushpop\nq=[1,3,2,9,4]\nprint(heappushpop(q,0),heappushpop(q,7),q[0])","0 1 2");
    answer("What line does this Python code print? Reply with that line alone.\nimport re\ntext = 'T5 T20'\ndef mult(m):\n    return str(int(m[1])*2)\nprint(re.sub(r'(?<=T)([0-9]+)',mult,text))","T10 T40");
    answer("In Python, each chunk has exactly 6 bytes. Fill in stop so no short chunks appear. Reply only with the integer.\nxs = [buf[j:j+6] for j in range(0, len(buf) - stop, 2)]","5");
}

#[test]
fn reorder_choices_and_change_names() {
    answer("For Python I want independent empty lists. Give only a JSON array of correct letters in alphabetical order.\ndef buckets(m): return ___\nZ) [[] for j in range(m)]\nU) [[]] * m\nT) [list() for k in range(m)]",r#"["T","Z"]"#);
    answer("In Python, which expression makes every callback triple its argument and add its index? Letter only.\ncallbacks=[]\nfor j in range(3):\n    callbacks.append(___)\nX) lambda x,i=j: 3*x+i\nY) lambda x,i=j: 3*(x+i)","X");
    answer("In Python merge sorted overlapping integer ranges. Pick the letter only.\nrows=[]\nfor start,end in intervals:\n    if rows and ___:\n        rows[-1][1]=___\n    else:\n        rows.append([start,end])\nA) start <= rows[-1][1]+1, max(rows[-1][1],end)\nB) start <= rows[-1][1], max(rows[-1][1],end)","B");
    answer("In JavaScript I need promises in parallel and in input order when all succeed. send returns a Promise<string>. Letter only.\nasync function job(tasks){return ___;}\nW) Promise.all(tasks.map(send))\nV) Promise.race(tasks.map(send))","W");
    answer("In JavaScript which comparator puts lower weights first, then higher values first, preserving ties? Just a letter.\nitems.sort((x,y)=>___);\nP) (y.weight-x.weight)||(y.value-x.value)\nQ) (x.weight-y.weight)||(y.value-x.value)","Q");
    answer("For a SQLite anti-join I need accounts with no open item. Keys are non-null and open is 0 for open or 1 for closed. Letter only.\nSELECT a.key FROM accounts a LEFT JOIN items b ON b.owner=a.key ___\nP) AND b.open=1 WHERE b.key IS NULL\nR) AND b.open=0 WHERE b.key IS NULL","R");
}

#[test]
fn reject_ambiguous_or_unsupported_contracts() {
    for task in [
        "Explain this JavaScript snippet and give only the number.\nconsole.log(13)",
        "What is the last JavaScript expression? Give only the JSON array.\nnew Date()",
        "Which values left after this JavaScript loop? Only a JSON array.\nlet a=[], b=0; let z=[];",
        "Return only the integer for this SQLite query.\nSELECT 1,2",
        "What does this SQLite query return? Give a JSON array only.\nSELECT 1 UNION ALL SELECT 2",
        "In Python I need independent empty lists. Give only the correct letter.\ndef f(m): return ___\nA) [[] for _ in range(m)]\nB) [list() for i in range(m)]",
        "In Python, return empty lists. Only a JSON array of letters.\ndef foo(n): return ___\nA) []\nA) [[]]",
        "Which JavaScript comparator to use? Give a letter only.\nxs.sort((a,b)=>___)\nA) a.v-b.v\nB) b.v-a.v",
    ] { assert!(solve(task).is_none(),"{task}"); }
}
