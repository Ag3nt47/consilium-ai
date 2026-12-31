//! An OpenAPI 3 description, read into the small model that the clients are generated from and the
//! calls are made with. What the model cannot say is left out and named, never guessed.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

const MAX_OPERATIONS: usize = 500;
const MAX_DEPTH: usize = 24;
const METHODS: [&str; 7] = ["get", "put", "post", "delete", "patch", "head", "options"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Type {
    Any,
    Null,
    Text,
    Number,
    Integer,
    Boolean,
    Choice { of: Vec<Value> },
    List { of: Box<Type> },
    Object { fields: Vec<Field>, more: Option<Box<Type>> },
    Named { name: String },
    Either { of: Vec<Type> },
    All { of: Vec<Type> },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    pub required: bool,
    pub about: String,
    pub kind: Type,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place { Path, Query, Header }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    pub place: Place,
    pub required: bool,
    pub about: String,
    pub kind: Type,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Body {
    pub required: bool,
    pub kind: Type,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Operation {
    pub id: String,
    /// In capitals.
    pub method: String,
    pub path: String,
    pub about: String,
    pub params: Vec<Param>,
    pub body: Option<Body>,
    pub answer: Option<Type>,
}

/// Where the key goes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "lowercase")]
pub enum Sign {
    None,
    Bearer,
    Header { name: String },
    Query { name: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Api {
    pub title: String,
    pub servers: Vec<String>,
    pub sign: Sign,
    pub types: BTreeMap<String, Type>,
    pub operations: Vec<Operation>,
    /// What was left out, and why.
    pub left_out: Vec<String>,
}

/// How many types one description may spell out. References that go round multiply without end.
const MAX_TYPES: usize = 200_000;

struct Reader<'a> {
    whole: &'a Value,
    left: std::cell::Cell<usize>,
}

fn line(value: &Value, most: usize) -> String {
    value.as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(most).collect()
}

fn name_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= 120 && !name.chars().any(|c| c.is_control())
}

impl<'a> Reader<'a> {
    /// The value itself, or what its `$ref` in this document leads to.
    fn follow(&self, mut value: &'a Value) -> Result<&'a Value, String> {
        for _ in 0..MAX_DEPTH {
            let Some(place) = value.get("$ref") else { return Ok(value) };
            let place = place.as_str().and_then(|place| place.strip_prefix('#')).ok_or("it refers to another document")?;
            value = self.whole.pointer(place).ok_or_else(|| format!("it refers to {place}, which is not there"))?;
        }
        Err("its references go round in a circle".into())
    }

    fn kind(&self, schema: &'a Value, depth: usize) -> Result<Type, String> {
        if depth > MAX_DEPTH {
            return Err("its types are nested too deep".into());
        }
        if self.left.get() == 0 {
            return Err("the description has too many types".into());
        }
        self.left.set(self.left.get() - 1);
        if let Some(name) = schema["$ref"].as_str().and_then(|place| place.strip_prefix("#/components/schemas/")) {
            let name = name.replace("~1", "/").replace("~0", "~");
            self.whole["components"]["schemas"].get(&name).ok_or_else(|| format!("it refers to the type {name}, which is not there"))?;
            return Ok(Type::Named { name });
        }
        let schema = self.follow(schema)?;
        let Some(fields) = schema.as_object() else { return Ok(Type::Any) };
        let several = |key: &str| -> Result<Option<Vec<Type>>, String> {
            fields.get(key).and_then(Value::as_array).filter(|all| !all.is_empty()).map(|all| all.iter().map(|one| self.kind(one, depth + 1)).collect()).transpose()
        };
        let kind = if let Some(of) = schema["enum"].as_array().filter(|of| !of.is_empty() && of.len() <= 500 && of.iter().all(|one| !one.is_object() && !one.is_array())) {
            Type::Choice { of: of.clone() }
        } else if let Some(only) = schema.get("const").filter(|one| !one.is_object() && !one.is_array()) {
            Type::Choice { of: vec![only.clone()] }
        } else if let Some(mut of) = several("allOf")? {
            // Fields beside allOf belong to it as well.
            if fields.contains_key("properties") { of.push(self.object(schema, depth)?); }
            if of.len() == 1 { of.remove(0) } else { Type::All { of } }
        } else if let Some(of) = several("oneOf")?.or(several("anyOf")?) {
            if of.len() == 1 { of.into_iter().next().unwrap_or(Type::Any) } else { Type::Either { of } }
        } else {
            match &schema["type"] {
                Value::Array(names) => {
                    let of = names.iter().filter_map(Value::as_str).map(|name| self.plain(name, schema, depth)).collect::<Result<Vec<_>, _>>()?;
                    match of.len() { 0 => Type::Any, 1 => of.into_iter().next().unwrap_or(Type::Any), _ => Type::Either { of } }
                }
                Value::String(name) => self.plain(name, schema, depth)?,
                _ if fields.contains_key("properties") => self.object(schema, depth)?,
                _ => Type::Any,
            }
        };
        Ok(if schema["nullable"] == true { Type::Either { of: vec![kind, Type::Null] } } else { kind })
    }

    fn plain(&self, name: &str, schema: &'a Value, depth: usize) -> Result<Type, String> {
        Ok(match name {
            "string" => Type::Text,
            "number" => Type::Number,
            "integer" => Type::Integer,
            "boolean" => Type::Boolean,
            "null" => Type::Null,
            "array" => Type::List { of: Box::new(self.kind(schema.get("items").unwrap_or(&Value::Null), depth + 1)?) },
            "object" => self.object(schema, depth)?,
            _ => Type::Any,
        })
    }

    fn object(&self, schema: &'a Value, depth: usize) -> Result<Type, String> {
        let required = |name: &str| schema["required"].as_array().is_some_and(|all| all.iter().any(|one| one == name));
        let fields = schema["properties"].as_object().into_iter().flatten().filter(|(name, _)| name_ok(name)).map(|(name, field)| {
            Ok(Field { name: name.clone(), required: required(name), about: line(&field["description"], 200), kind: self.kind(field, depth + 1)? })
        }).collect::<Result<Vec<_>, String>>()?;
        let more = match schema.get("additionalProperties") {
            Some(Value::Bool(false)) => None,
            Some(kind @ Value::Object(_)) => Some(Box::new(self.kind(kind, depth + 1)?)),
            _ if fields.is_empty() => Some(Box::new(Type::Any)),
            _ => None,
        };
        Ok(Type::Object { fields, more })
    }

    fn json_of(&self, content: &'a Value) -> Option<&'a Value> {
        let content = content.as_object()?;
        content.iter().find(|(name, _)| {
            let name = name.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
            name == "application/json" || name.ends_with("+json")
        }).map(|(_, media)| media.get("schema").unwrap_or(&Value::Null))
    }

    fn operation(&self, path: &str, method: &str, shared: &'a Value, raw: &'a Value) -> Result<Operation, String> {
        let mut params: Vec<Param> = Vec::new();
        for param in shared.as_array().into_iter().flatten().chain(raw["parameters"].as_array().into_iter().flatten()) {
            let param = self.follow(param)?;
            let name = param["name"].as_str().filter(|name| name_ok(name)).ok_or("one of its parameters has no name")?.to_owned();
            let required = param["required"] == true;
            let place = match param["in"].as_str() {
                Some("path") => Place::Path,
                Some("query") => Place::Query,
                Some("header") => Place::Header,
                Some("cookie") if !required => continue,
                _ => return Err(format!("its parameter {name} is sent in a way that is not supported")),
            };
            // These are not the caller's to choose.
            if place == Place::Header && (["authorization", "accept", "content-type", "host", "cookie", "content-length", "transfer-encoding", "connection"].contains(&name.to_ascii_lowercase().as_str())
                || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')) {
                continue;
            }
            let schema = param.get("schema").or_else(|| self.json_of(&param["content"])).unwrap_or(&Value::Null);
            let made = Param { required: required || place == Place::Path, about: line(&param["description"], 300), kind: self.kind(schema, 0)?, name, place };
            // The operation's own parameter replaces the one all of the path share.
            params.retain(|other| other.name != made.name || other.place != made.place);
            params.push(made);
        }
        let named: Vec<&str> = path.split('{').skip(1).filter_map(|rest| rest.split_once('}').map(|(name, _)| name)).collect();
        if named.iter().any(|name| !params.iter().any(|param| param.place == Place::Path && param.name == *name))
            || params.iter().any(|param| param.place == Place::Path && !named.contains(&param.name.as_str())) {
            return Err("the parameters in its path are not the ones it describes".into());
        }
        let body = match raw.get("requestBody") {
            None => None,
            Some(body) => {
                let body = self.follow(body)?;
                match self.json_of(&body["content"]) {
                    Some(schema) => Some(Body { required: body["required"] == true, kind: self.kind(schema, 0)? }),
                    None if body["required"] == true => return Err("it needs a body that is not JSON".into()),
                    None => None,
                }
            }
        };
        let answer = raw["responses"].as_object().into_iter().flatten().find(|(code, _)| code.starts_with('2'))
            .and_then(|(_, answer)| self.follow(answer).ok()).and_then(|answer| self.json_of(&answer["content"])).map(|schema| self.kind(schema, 0)).transpose()?;
        let about = [&raw["summary"], &raw["description"]].iter().map(|text| line(text, 300)).find(|text| !text.is_empty()).unwrap_or_default();
        Ok(Operation { id: String::new(), method: method.to_ascii_uppercase(), path: path.into(), about, params, body, answer })
    }

    fn sign(&self) -> (Sign, Option<String>) {
        let schemes: Vec<&Value> = self.whole["components"]["securitySchemes"].as_object().into_iter().flatten().filter_map(|(_, scheme)| self.follow(scheme).ok()).collect();
        for scheme in &schemes {
            let name = scheme["name"].as_str().filter(|name| !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
            match (scheme["type"].as_str(), scheme["in"].as_str(), name) {
                (Some("http"), _, _) if scheme["scheme"].as_str().is_some_and(|scheme| scheme.eq_ignore_ascii_case("bearer")) => return (Sign::Bearer, None),
                (Some("apiKey"), Some("header"), Some(name)) => return (Sign::Header { name: name.into() }, None),
                (Some("apiKey"), Some("query"), Some(name)) => return (Sign::Query { name: name.into() }, None),
                (Some("oauth2" | "openIdConnect"), _, _) => return (Sign::Bearer, Some("Signing in through a web page is not done here. Give an access token as the key.".into())),
                _ => {}
            }
        }
        (Sign::None, (!schemes.is_empty()).then(|| "Its way of signing in is not supported, so calls are made without a key.".into()))
    }
}

/// An id that can be a word in any language: letters, digits and underscores.
fn word(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() { out.push(c); } else if !out.is_empty() && !out.ends_with('_') { out.push('_'); }
    }
    let out = out.trim_end_matches('_').chars().take(80).collect::<String>();
    if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) { format!("op_{out}") } else { out }
}

pub fn read(whole: &Value) -> Result<Api, String> {
    match whole["openapi"].as_str() {
        Some(version) if version.starts_with("3.0") || version.starts_with("3.1") => {}
        Some(version) => return Err(format!("OpenAPI {} is not supported, only 3.0 and 3.1.", version.chars().take(20).collect::<String>())),
        None if whole.get("swagger").is_some() => return Err("This is Swagger 2. Convert it to OpenAPI 3 first.".into()),
        None => return Err("This is not an OpenAPI description: it has no \"openapi\" line.".into()),
    }
    let reader = Reader { whole, left: std::cell::Cell::new(MAX_TYPES) };
    let mut left_out = Vec::new();
    let mut types = BTreeMap::new();
    for (name, schema) in whole["components"]["schemas"].as_object().into_iter().flatten().filter(|(name, _)| name_ok(name)) {
        types.insert(name.clone(), reader.kind(schema, 0).unwrap_or_else(|why| { left_out.push(format!("The type {name}: {why}.")); Type::Any }));
    }
    let mut operations: Vec<Operation> = Vec::new();
    for (path, item) in whole["paths"].as_object().unwrap_or(&Map::new()) {
        let item = match reader.follow(item) { Ok(item) => item, Err(why) => { left_out.push(format!("{path}: {why}.")); continue } };
        for method in METHODS {
            let Some(raw) = item.get(method) else { continue };
            if operations.len() == MAX_OPERATIONS {
                left_out.push(format!("Everything after the first {MAX_OPERATIONS} operations."));
                break;
            }
            let place = format!("{} {path}", method.to_ascii_uppercase());
            if !path.starts_with('/') || path.contains(['?', '#', '\\']) || path.split('/').any(|part| matches!(part, "." | "..")) || path.chars().any(char::is_control) {
                left_out.push(format!("{place}: its path is not one that can be called."));
                continue;
            }
            match reader.operation(path, method, &item["parameters"], raw) {
                Ok(mut made) => {
                    let first = word(raw["operationId"].as_str().filter(|id| !id.is_empty()).unwrap_or(&format!("{method} {path}")));
                    made.id = first.clone();
                    let mut count = 2;
                    while operations.iter().any(|other| other.id.eq_ignore_ascii_case(&made.id)) { made.id = format!("{first}_{count}"); count += 1; }
                    operations.push(made);
                }
                Err(why) => left_out.push(format!("{place}: {why}.")),
            }
        }
    }
    if operations.is_empty() {
        return Err(format!("There is no operation in it that can be called. {}", left_out.join(" ").chars().take(400).collect::<String>()).trim().into());
    }
    let (sign, more) = reader.sign();
    left_out.extend(more);
    let servers = whole["servers"].as_array().into_iter().flatten().filter_map(|server| {
        let mut url = server["url"].as_str()?.to_owned();
        for (name, variable) in server["variables"].as_object().into_iter().flatten() {
            url = url.replace(&format!("{{{name}}}"), variable["default"].as_str()?);
        }
        crate::messenger::http::checked_base(&url).ok()
    }).take(10).collect();
    let title = line(&whole["info"]["title"], 60);
    Ok(Api { title: if title.is_empty() { "API".into() } else { title }, servers, sign, types, operations, left_out })
}

#[cfg(test)]
#[path = "../api_model_tests.rs"]
mod tests;
