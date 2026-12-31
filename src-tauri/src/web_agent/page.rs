//! A page that can be worked in through the browser's own control protocol: the one page of the
//! separate browser (`browser.rs`), or a web page the person has open (`pane.rs`).

use serde_json::{json, Value};
use std::future::Future;

pub trait Page: Sync {
    /// One command of the control protocol, for this page.
    fn call(&self, method: &str, params: Value) -> impl Future<Output = Result<Value, String>> + Send;
    fn is_open(&self) -> bool;
    /// Whether the page has asked for nothing for a moment, where that can be known.
    fn quiet(&self) -> bool { true }
    /// The page's address and title, as the browser itself has them.
    fn whereabouts(&self) -> impl Future<Output = Result<(String, String), String>> + Send;

    /// Runs one of this module's own functions beside the page, in a world its scripts cannot
    /// reach, and gives back what it returns.
    fn ask(&self, function: &str, args: Value) -> impl Future<Output = Result<Value, String>> + Send {
        async move {
            let tree = self.call("Page.getFrameTree", json!({})).await?;
            let frame = tree["frameTree"]["frame"]["id"].as_str().ok_or("The page has gone.")?;
            let world = self.call("Page.createIsolatedWorld", json!({ "frameId": frame, "worldName": "consilium" })).await?;
            let result = self.call("Runtime.callFunctionOn", json!({
                "functionDeclaration": include_str!("page.js"), "executionContextId": world["executionContextId"],
                "arguments": [{ "value": function }, { "value": args }], "returnByValue": true, "awaitPromise": true,
            })).await?;
            if let Some(why) = result["exceptionDetails"]["exception"]["description"].as_str().or(result["exceptionDetails"]["text"].as_str()) {
                return Err(format!("The page could not be read: {}", why.lines().next().unwrap_or_default()));
            }
            Ok(result["result"]["value"].clone())
        }
    }
}
