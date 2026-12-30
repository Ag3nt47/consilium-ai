use super::*;
use super::super::embed::scripted::{answer, serve, Server};
use crate::test_support::{temp, Folder};

const POLITE: Manners = Manners { answering: || false, short_of_memory: || false };

fn files(server: &Server) -> (Files, Arc<Config>, Folder) {
    let data = temp("meaning-files");
    let config = Arc::new(Config::load(data.0.join("council.json")));
    config.set_meaning_search(true).unwrap();
    config.set_meaning_model(&server.url, "topics").unwrap();
    (Files::new(&data.0, config.clone(), POLITE), config, data)
}

fn take(n: u8, text: &str) -> Take {
    Take { key: [n; 16], print: [n; 8], text: text.into() }
}

#[tokio::test]
async fn passages_are_learned_once_found_by_their_topic_and_kept_over_a_restart() {
    let server = serve(answer).await;
    let (files, config, data) = files(&server);
    let stop = CancellationToken::new();
    let all = || vec![take(1, "a summit walk"), take(2, "the invoice"), take(3, "soup recipe")];
    assert_eq!(files.take_in([7; 16], all(), &stop).await.unwrap(), 3);
    assert_eq!(files.take_in([7; 16], all(), &stop).await.unwrap(), 0, "known already");
    assert_eq!(files.take_in([8; 16], vec![take(4, "another trail")], &stop).await.unwrap(), 1);
    assert_eq!(files.nearest([7; 16], "a hike", 1).await.unwrap(), [[1; 16]], "another folder's passages are not given");
    let known = |n: u8| ([n; 16], [n; 8]);
    assert_eq!(files.unknown(&[known(1), known(9), ([2; 16], [0; 8])]), HashSet::from([[9; 16], [2; 16]]), "a new one and a changed one");
    let full = Files { cap: files.state().bytes as usize, ..Files::new(&data.0, config.clone(), POLITE) };
    assert!(full.state().kept == 4 && full.unknown(&[known(9)]).is_empty(), "no room, so nothing is read for it");
    let asked = server.requests();
    assert_eq!(files.like([7; 16], &[[1; 16]], 9).first(), Some(&[2; 16]));
    assert_eq!(server.requests(), asked, "likeness is worked out from what is known");

    let again = Files::new(&data.0, config.clone(), POLITE);
    assert_eq!(again.state().kept, 4);
    again.keep_only([7; 16], &HashSet::from([[2; 16]]));
    again.keep_folders(&HashSet::from([[7; 16]]));
    assert_eq!(again.nearest([7; 16], "a hike", 9).await.unwrap(), [[2; 16]]);
    let words = std::fs::read(data.0.join("library-index/vectors.bin")).unwrap();
    assert!(!words.windows(7).any(|part| part == b"invoice"), "no words are kept");
    again.forget().unwrap();
    assert!(!data.0.join("library-index").exists() && again.state().kept == 0);
}

#[tokio::test]
async fn nothing_is_sent_while_search_by_meaning_is_off_or_has_no_model() {
    let server = serve(answer).await;
    let (files, config, _data) = files(&server);
    config.set_meaning_search(false).unwrap();
    let stop = CancellationToken::new();
    assert_eq!(files.take_in([7; 16], vec![take(1, "a summit")], &stop).await.unwrap(), 0);
    assert!(files.nearest([7; 16], "a hike", 1).await.unwrap().is_empty());
    assert_eq!((server.requests(), files.state()), (0, ModelState::default()));
}

#[tokio::test]
async fn a_model_that_fails_is_reported_and_one_long_passage_does_not_stop_the_rest() {
    let server = serve(|path, body| {
        let long = body["input"].as_array().is_some_and(|texts| texts.iter().any(|text| text.as_str().unwrap().len() > 100));
        if long { (400, String::new(), "{\"error\":\"too long\"}".into()) } else { answer(path, body) }
    }).await;
    let (files, config, _data) = files(&server);
    let stop = CancellationToken::new();
    let long = "a long walk to the summit ".repeat(6);
    assert_eq!(files.take_in([7; 16], vec![take(1, &long), take(2, "invoice"), take(3, &long.repeat(9))], &stop).await.unwrap(), 3);
    assert_eq!(files.nearest([7; 16], "a hike", 9).await.unwrap()[0], [1; 16]);
    config.set_meaning_model("http://127.0.0.1:9", "topics-two").unwrap();
    assert!(files.take_in([7; 16], vec![take(1, "x")], &stop).await.is_err());
    assert!(!files.state().problem.is_empty());
}

/// Against a real model: `MEANING_SERVER=http://127.0.0.1:8080 MEANING_MODEL=bge-small LIBRARY_ROOT=.. cargo test --lib a_real_embedding -- --ignored --nocapture`
#[tokio::test]
#[ignore = "needs a real embedding model"]
async fn a_real_embedding_model_finds_what_shares_no_word_with_the_question() {
    let data = temp("meaning-real");
    let config = Arc::new(Config::load(data.0.join("council.json")));
    config.set_meaning_search(true).unwrap();
    config.set_meaning_model(&std::env::var("MEANING_SERVER").unwrap(), &std::env::var("MEANING_MODEL").unwrap()).unwrap();
    let files = Files::new(&data.0, config, POLITE);
    let texts = ["The boiler makes a loud banging noise at night.", "Our flight to Lisbon leaves on Tuesday morning.", "Add two eggs and fold in the flour.",
        "The function returns an error when the file is locked.", "She renewed her passport last week."];
    let taken: Vec<Take> = texts.iter().enumerate().map(|(n, text)| take(n as u8 + 1, text)).collect();
    files.take_in([7; 16], taken, &CancellationToken::new()).await.unwrap();
    for (question, wanted) in [("heating system problem", 1), ("travel plans", 2), ("baking a cake", 3), ("cannot open document in use", 4), ("identity papers", 5)] {
        let found = files.nearest([7; 16], question, 5).await.unwrap();
        println!("{question}: {:?}", found.iter().map(|key| texts[key[0] as usize - 1]).collect::<Vec<_>>());
        assert_eq!(found[0], [wanted; 16], "{question}");
    }
}
