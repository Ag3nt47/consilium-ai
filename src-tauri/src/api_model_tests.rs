//! `tests/fixtures/pet-api.json` is what the window reads out of the YAML beside it, and
//! `pet-api.model.json` is what the code generator's tests start from. Both are held to this.

use super::*;
use serde_json::json;

fn pets() -> Api {
    read(&serde_json::from_str(include_str!("../../tests/fixtures/pet-api.json")).unwrap()).unwrap()
}

#[test]
fn a_description_becomes_the_model_the_code_is_generated_from() {
    let made = serde_json::to_value(pets()).unwrap();
    let kept: serde_json::Value = serde_json::from_str(include_str!("../../tests/fixtures/pet-api.model.json")).unwrap();
    assert_eq!(made, kept, "tests/fixtures/pet-api.model.json should be:\n{}", serde_json::to_string(&made).unwrap());
}

#[test]
fn what_cannot_be_called_is_left_out_by_name() {
    let api = pets();
    let ids: Vec<&str> = api.operations.iter().map(|operation| operation.id.as_str()).collect();
    assert_eq!(ids, ["listPets", "listPets_2", "get_pets_pet_id", "class"]);
    assert_eq!(api.servers, ["https://pets.example.org/v1"], "an address without encryption is not offered");
    assert_eq!(api.sign, Sign::Header { name: "X-Api-Key".into() });
    assert!(api.left_out.iter().any(|why| why.contains("POST /photos") && why.contains("not JSON")) && api.left_out.iter().any(|why| why.contains("GET /broken/{id}")), "{:?}", api.left_out);
    assert_eq!(api.operations[0].params.iter().map(|param| param.name.as_str()).collect::<Vec<_>>(), ["X-Trace", "limit", "tag"]);
}

#[test]
fn circles_and_strange_descriptions_end_in_a_sentence() {
    let base = |paths: serde_json::Value, schemas: serde_json::Value| json!({ "openapi": "3.1.0", "info": { "title": "T" }, "paths": paths, "components": { "schemas": schemas, "parameters": { "A": { "$ref": "#/components/parameters/A" } } } });
    let ok = json!({ "/a": { "get": {} } });
    assert!(read(&base(json!({ "/a": { "get": { "parameters": [{ "$ref": "#/components/parameters/A" }] } } }), json!({}))).unwrap_err().contains("round in a circle"));
    assert!(read(&base(json!({ "/a": { "get": { "parameters": [{ "$ref": "https://example.org/x#/A" }] } } }), json!({}))).unwrap_err().contains("another document"));
    assert!(read(&base(json!({ "/a/../b": { "get": {} }, "a": { "get": {} } }), json!({}))).is_err());
    let mut deep = json!({ "type": "string" });
    for _ in 0..60 { deep = json!({ "type": "array", "items": deep }); }
    let api = read(&base(ok.clone(), json!({ "Deep": deep, "Self": { "type": "array", "items": { "$ref": "#/components/schemas/Self" } }, "Maybe": { "type": ["string", "null"] } }))).unwrap();
    assert_eq!(api.types["Deep"], Type::Any);
    assert_eq!(api.types["Self"], Type::List { of: Box::new(Type::Named { name: "Self".into() }) });
    assert_eq!(api.types["Maybe"], Type::Either { of: vec![Type::Text, Type::Null] });
    assert_eq!(api.operations[0].id, "get_a");
    for (wrong, why) in [(json!({ "swagger": "2.0" }), "Swagger 2"), (json!({ "openapi": "4.0" }), "only 3.0 and 3.1"), (json!([]), "not an OpenAPI"), (json!({ "openapi": "3.0.0" }), "no operation")] {
        assert!(read(&wrong).unwrap_err().contains(why), "{why}");
    }
}
