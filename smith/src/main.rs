//! Bounded native tool-call spikes for fixed arithmetic and file tasks.
#[path = "../../cli/src/json.rs"]
mod json;

#[cfg(unix)]
mod file_demo;

use json::{parse, quote, Value};
use std::io::{self, Read};
use std::process::ExitCode;

const LIMIT: usize = 128 * 1024;
const PROMPT: &str = "Use add_integers exactly once to add 23 and 19. After the tool result, reply with just the decimal answer.";
const SYSTEM: &str = "You are Smith. Use only the provided tool. Follow the user's instructions.";
const TOOL: &str = r#"{"type":"function","function":{"name":"add_integers","description":"Add two signed integers","parameters":{"type":"object","properties":{"a":{"type":"integer"},"b":{"type":"integer"}},"required":["a","b"],"additionalProperties":false}}}"#;

fn request(model: &str, continuation: &str, first: bool) -> String {
    let choice = if first {
        r#"{"type":"function","function":{"name":"add_integers"}}"#
    } else {
        r#""none""#
    };
    format!(
        r#"{{"model":{},"messages":[{{"role":"system","content":{}}},{{"role":"user","content":{}}}{}],"tools":[{}],"tool_choice":{},"stream":false}}"#,
        quote(model), quote(SYSTEM), quote(PROMPT), continuation, TOOL, choice
    )
}

fn require_unique(value: &Value) -> Result<(), &'static str> {
    match value {
        Value::Obj(items) => {
            let mut keys = std::collections::HashSet::new();
            for (key, val) in items {
                if !keys.insert(key) {
                    return Err("duplicate JSON member");
                }
                require_unique(val)?;
            }
        }
        Value::Arr(items) => {
            for val in items {
                require_unique(val)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn decode(raw: &str) -> Result<Value, &'static str> {
    if raw.len() > LIMIT {
        return Err("response too large");
    }
    let value = parse(raw).map_err(|_| "invalid JSON response")?;
    require_unique(&value)?;
    Ok(value)
}

fn field<'a>(value: &'a Value, key: &str) -> Result<&'a Value, &'static str> {
    value.get(key).ok_or("missing response field")
}

fn string<'a>(value: &'a Value, key: &str) -> Result<&'a str, &'static str> {
    field(value, key)?.as_str().ok_or("expected string")
}

fn single<'a>(value: &'a Value, key: &str) -> Result<&'a Value, &'static str> {
    match field(value, key)?.as_arr() {
        Some([item]) => Ok(item),
        _ => Err("expected exactly one item"),
    }
}

fn choice(value: &Value) -> Result<&Value, &'static str> {
    let choice = single(value, "choices")?;
    let message = field(choice, "message")?;
    if string(message, "role")? != "assistant" {
        return Err("invalid message role");
    }
    Ok(choice)
}

fn integer(value: &Value, key: &str) -> Result<i64, &'static str> {
    match field(value, key)? {
        Value::Num(raw) => raw.parse().map_err(|_| "invalid integer"),
        _ => Err("expected integer"),
    }
}

fn execute(raw: &str) -> Result<String, &'static str> {
    let value = decode(raw)?;
    let choice = choice(&value)?;
    if string(choice, "finish_reason")? != "tool_calls" {
        return Err("expected tool_calls finish reason");
    }
    let call = single(field(choice, "message")?, "tool_calls")?;
    let id = string(call, "id")?;
    if id.is_empty() || id.len() > 128 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Err("invalid tool call id");
    }
    if string(call, "type")? != "function" {
        return Err("unsupported tool type");
    }
    let function = field(call, "function")?;
    if string(function, "name")? != "add_integers" {
        return Err("unsupported tool");
    }
    let args = decode(string(function, "arguments")?)?;
    if args.as_obj().map(|items| items.len()) != Some(2) {
        return Err("unexpected tool arguments");
    }
    let a = integer(&args, "a")?;
    let b = integer(&args, "b")?;
    if !((a == 23 && b == 19) || (a == 19 && b == 23)) {
        return Err("arguments do not match the fixed smoke task");
    }
    let sum = a.checked_add(b).ok_or("integer overflow")?;
    // Construct the assistant turn from validated fields; never replay untrusted content.
    Ok(format!(
        r#",{{"role":"assistant","content":null,"tool_calls":[{{"id":{},"type":"function","function":{{"name":"add_integers","arguments":{}}}}}]}},{{"role":"tool","tool_call_id":{},"content":{}}}"#,
        quote(id), quote(&format!(r#"{{"a":{a},"b":{b}}}"#)), quote(id), quote(&sum.to_string())
    ))
}

fn verify(raw: &str) -> Result<(), &'static str> {
    let value = decode(raw)?;
    let choice = choice(&value)?;
    let message = field(choice, "message")?;
    if string(choice, "finish_reason")? != "stop"
        || !matches!(message.get("tool_calls"), None | Some(Value::Null))
        || string(message, "content")?.trim() != "42"
    {
        return Err("final response does not match the tool result");
    }
    Ok(())
}

fn read_input() -> Result<String, &'static str> {
    let mut raw = String::new();
    io::stdin().take((LIMIT + 1) as u64).read_to_string(&mut raw).map_err(|_| "failed to read input")?;
    if raw.len() > LIMIT {
        return Err("response too large");
    }
    Ok(raw)
}

fn valid_model(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= 128
        && model
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_./:".contains(&byte))
}

fn run(args: &[String]) -> Result<(), &'static str> {
    match args {
        [command, model] if command == "file-demo" => {
            if !valid_model(model) {
                return Err("invalid model id");
            }
            #[cfg(unix)]
            file_demo::run(
                model,
                io::stdin().lock(),
                io::stdout().lock(),
                io::stderr().lock(),
            )?;
            #[cfg(not(unix))]
            return Err("file-demo requires Unix");
        }
        [command, model] if command == "request" || command == "continue" => {
            if !valid_model(model) {
                return Err("invalid model id");
            }
            if command == "request" {
                println!("{}", request(model, "", true));
            } else {
                println!("{}", request(model, &execute(&read_input()?)?, false));
            }
        }
        [command] if command == "verify" => {
            verify(&read_input()?)?;
            println!("PASS: final response matches tool result (42)");
        }
        _ => return Err("usage: smith request MODEL | continue MODEL | verify | file-demo MODEL"),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("smith: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CALL: &str = r#"{"choices":[{"finish_reason":"tool_calls","message":{"role":"assistant","tool_calls":[{"id":"call_1","type":"function","function":{"name":"add_integers","arguments":"{\"a\":23,\"b\":19}"}}]}}]}"#;
    const FINAL: &str = r#"{"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"42"}}]}"#;

    #[test]
    fn native_round_trip() {
        let data = execute(CALL).unwrap();
        let body = decode(&request("test-model", &data, false)).unwrap();
        let messages = field(&body, "messages").unwrap().as_arr().unwrap();
        assert_eq!(messages.len(), 4);
        assert_eq!(string(&messages[3], "tool_call_id").unwrap(), "call_1");
        assert_eq!(string(&messages[3], "content").unwrap(), "42");
        assert_eq!(string(&body, "tool_choice").unwrap(), "none");
        assert!(verify(FINAL).is_ok());
    }

    #[test]
    fn rejects_unadvertised_tool() {
        assert!(execute(&CALL.replace("add_integers", "unknown")).is_err());
    }

    #[test]
    fn rejects_wrong_arguments() {
        assert!(execute(&CALL.replace("23", "24")).is_err());
        assert!(execute(&CALL.replace("23", "1.5")).is_err());
    }

    #[test]
    fn rejects_duplicate_fields() {
        assert!(decode(r#"{"x":1,"x":2}"#).is_err());
        assert!(execute(&CALL.replace(r#"\"a\":23"#, r#"\"a\":23,\"a\":23"#)).is_err());
    }

    #[test]
    fn rejects_wrong_finish_and_id() {
        assert!(execute(&CALL.replace("tool_calls\",\"message", "stop\",\"message")).is_err());
        assert!(execute(&CALL.replace("call_1", "")).is_err());
    }

    #[test]
    fn rejects_trailing_and_large_responses() {
        assert!(execute(&format!("{CALL} trailing")).is_err());
        assert!(decode(&" ".repeat(LIMIT + 1)).is_err());
    }

    #[test]
    fn rejects_fake_final_answer() {
        assert!(verify(&FINAL.replace("42", "43")).is_err());
        assert!(verify(CALL).is_err());
    }
}
