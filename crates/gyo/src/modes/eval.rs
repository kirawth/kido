//! `eval`, which runs Rhai scripts, with `retain` and `reset` for what they leave behind.
//!
//! Rhai is synchronous, so a script gets a thread of its own. What it asks of the bot is waited for on
//! that thread with the runtime's handle.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kido::Result;
use kido::cache::Key;
use kido::client::{Client, RouteInfo};
use kido::handler::State;
use kido::http::Method;
use kido::model::UserId;
use rhai::module_resolvers::DummyModuleResolver;
use rhai::{AST, Dynamic, Engine, EvalAltResult, FnPtr, Map, Position, Scope};
use serde_json::{Number, Value};
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::time::{Instant, sleep, sleep_until};

use crate::audit::Outcome;
use crate::mode::{Body, Cancel, Mode, ModeContext, Output};
use crate::text::duration;

/// Values can be nested, and every level needs some of the stack to be copied, shown and dropped.
const STACK: usize = 128 * 1024 * 1024;
const OPERATIONS: u64 = 500_000_000;
const CALLS: usize = 64;
const EXPRESSION_DEPTH: usize = 64;
const VARIABLES: usize = 1000;
/// Most characters of a text, and most entries of a list or object.
const TEXT: usize = 4_000_000;
const ENTRIES: usize = 100_000;
/// Most text kept of `print`.
const PRINTED: usize = 1_000_000;
/// Deepest and largest value that is shown, sent or kept.
const DEEPEST: usize = 64;
const VALUES: usize = 200_000;
/// Time for a script to notice that it has to stop. Only a function of the bot itself can need longer.
const GRACE: Duration = Duration::from_secs(2);

type Fallible<T> = std::result::Result<T, Box<EvalAltResult>>;
type Setup = Box<dyn Fn(&mut Engine) + Send + Sync>;

pub(crate) struct Settings {
    pub constants: Vec<(String, Dynamic)>,
    pub setup: Vec<Setup>,
    pub timeout: Duration,
}

impl Default for Settings {
    fn default() -> Self {
        Self { constants: Vec::new(), setup: Vec::new(), timeout: Duration::from_secs(30) }
    }
}

/// What the scripts of an owner left behind.
#[derive(Clone, Default)]
struct Kept {
    variables: BTreeMap<String, Dynamic>,
    functions: AST,
    last: Dynamic,
}

#[derive(Default)]
struct Owners {
    kept: HashMap<UserId, Kept>,
    /// Those who want every script to start from nothing.
    forgetful: Vec<UserId>,
}

pub(crate) fn modes<S: State>(settings: Settings) -> Vec<Mode<S>> {
    let settings = Arc::new(settings);
    let owners = Arc::new(Mutex::new(Owners::default()));
    let (retaining, resetting) = (owners.clone(), owners.clone());
    vec![
        Mode::new("eval", "Run a Rhai script, the default without a mode", move |ctx| {
            let (settings, owners) = (settings.clone(), owners.clone());
            async move { run(&ctx, settings, owners).await }
        })
        .alias("e")
        .alias("rhai")
        .usage("eval <code>")
        .example("client.shards()")
        .example("rest.get(\"/users/@me\").username"),
        Mode::new("retain", "Choose whether variables are kept between scripts", move |ctx| {
            let owners = retaining.clone();
            async move { Ok(retain(&ctx, &owners)) }
        })
        .usage("retain [on|off]"),
        Mode::new("reset", "Forget the variables and functions of your scripts", move |ctx| {
            let owners = resetting.clone();
            async move {
                lock(&owners).kept.remove(&ctx.user_id());
                Result::Ok(Output::code("Your variables and functions are gone."))
            }
        }),
    ]
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn retain<S: State>(ctx: &ModeContext<S>, owners: &Mutex<Owners>) -> Output {
    let user = ctx.user_id();
    let mut owners = lock(owners);
    match ctx.input() {
        "" => {}
        "on" => owners.forgetful.retain(|&other| other != user),
        "off" => {
            owners.kept.remove(&user);
            if !owners.forgetful.contains(&user) {
                owners.forgetful.push(user);
            }
        }
        _ => return Output::code("Use `retain on` or `retain off`.").failed(),
    }
    Output::code(if owners.forgetful.contains(&user) {
        "Off: each script starts without the variables of the one before."
    } else {
        "On: variables, functions and `last` are kept until `reset` or a restart."
    })
}

/// How a script ended.
struct Ended {
    /// The value as JSON, or the error.
    result: std::result::Result<Value, String>,
    is_unit: bool,
    printed: String,
    /// `None` if there is nothing to keep.
    kept: Option<Kept>,
}

async fn run<S: State>(ctx: &ModeContext<S>, settings: Arc<Settings>, owners: Arc<Mutex<Owners>>) -> Result<Output> {
    let code = ctx.input().to_owned();
    if code.is_empty() {
        return Ok(Output::code("Usage: eval <code>").failed());
    }
    let user = ctx.user_id();
    let kept = {
        let owners = lock(&owners);
        (!owners.forgetful.contains(&user)).then(|| owners.kept.get(&user).cloned().unwrap_or_default())
    };
    let deadline = Instant::now() + settings.timeout;
    let bridge = Bridge { runtime: Handle::current(), cancel: ctx.cancel.clone(), deadline };
    let (client, about, limit) = (ctx.client().clone(), about(ctx), settings.timeout);
    let (send, ended) = oneshot::channel();
    // The thread ends with its script. A limit on time and the owner can both end that.
    std::thread::Builder::new().name("gyo-eval".into()).stack_size(STACK).spawn(move || {
        let runtime = bridge.runtime.clone();
        let _entered = runtime.enter();
        // Nobody waits any more if this fails.
        let _ = send.send(script(&code, client, about, &settings, bridge, kept));
    })?;

    let cancel = ctx.cancel.clone();
    let late = async {
        tokio::select! {
            () = cancel.cancelled() => sleep(GRACE).await,
            () = sleep_until(deadline + GRACE) => {}
        }
    };
    let ended = tokio::select! {
        ended = ended => ended.map_err(|_| "the script panicked")?,
        () = late => {
            let text = "The script does not stop. It probably waits in a function that the bot added.";
            return Ok(Output::code(text).failed());
        }
    };
    if let Some(new) = ended.kept {
        let mut owners = lock(&owners);
        if !owners.forgetful.contains(&user) {
            // Another script can have ended in the meantime.
            let kept = owners.kept.entry(user).or_default();
            kept.variables.extend(new.variables);
            kept.functions = kept.functions.merge(&new.functions);
            kept.last = new.last;
        }
    }
    let printed = ended.printed.trim_end_matches('\n').to_owned();
    Ok(match ended.result {
        Ok(_) if ended.is_unit => Output::code(if printed.is_empty() { "()".to_owned() } else { printed }),
        Ok(value) => {
            let mut output = Output::value(value);
            if let Body::Value { printed: shown, .. } = &mut output.body {
                *shown = printed;
            }
            output
        }
        Err(error) => {
            let text = if printed.is_empty() { error } else { format!("{printed}\n{error}") };
            let mut output = Output::code(text).failed();
            if Instant::now() >= deadline {
                output.outcome = Outcome::TimedOut;
                output = output.status(format!("stopped after {}", duration(limit)));
            }
            output
        }
    })
}

/// The `ctx` of a script.
fn about<S: State>(ctx: &ModeContext<S>) -> Map {
    let id = |id: Option<String>| id.map_or(Dynamic::UNIT, Dynamic::from);
    let message = ctx.message().map(|message| {
        let fields = [("id", message.id.to_string()), ("content", message.content.clone())];
        Dynamic::from_map(fields.into_iter().map(|(name, value)| (name.into(), value.into())).collect())
    });
    Map::from_iter([
        ("user_id".into(), id(Some(ctx.user_id().to_string()))),
        ("channel_id".into(), id(Some(ctx.channel_id().to_string()))),
        ("guild_id".into(), id(ctx.guild_id().map(|guild| guild.to_string()))),
        ("message".into(), message.unwrap_or(Dynamic::UNIT)),
    ])
}

/// Lets a script wait for something async.
#[derive(Clone)]
struct Bridge {
    runtime: Handle,
    cancel: Cancel,
    deadline: Instant,
}

impl Bridge {
    fn wait<T>(&self, future: impl Future<Output = T>) -> Fallible<T> {
        self.runtime.block_on(async {
            tokio::select! {
                output = future => Ok(output),
                () = self.cancel.cancelled() => Err(terminated()),
                () = sleep_until(self.deadline) => Err(terminated()),
            }
        })
    }

    fn is_over(&self) -> bool {
        self.cancel.is_cancelled() || Instant::now() >= self.deadline
    }
}

/// Unlike other errors, a script cannot catch this one.
fn terminated() -> Box<EvalAltResult> {
    EvalAltResult::ErrorTerminated(Dynamic::UNIT, Position::NONE).into()
}

fn script<S: State>(
    code: &str,
    client: Client<S>,
    about: Map,
    settings: &Settings,
    bridge: Bridge,
    kept: Option<Kept>,
) -> Ended {
    let printed = Arc::new(Mutex::new(String::new()));
    let engine = engine(settings, &bridge, &printed);
    let engine = with_bot(engine, &client, &bridge);
    let keeps = kept.is_some();
    let Kept { variables, functions, last } = kept.unwrap_or_default();

    let mut scope = Scope::new();
    for (name, value) in &settings.constants {
        scope.push_constant_dynamic(name.as_str(), value.clone());
    }
    scope.push("client", Bot).push("rest", Rest).push("cache", Cache).push("ctx", about).push_dynamic("last", last);
    let given = scope.len();
    for (name, value) in variables {
        scope.push_dynamic(name, value);
    }

    let result = engine.compile(code).map_err(Box::<EvalAltResult>::from).and_then(|ast| {
        let ast = functions.merge(&ast);
        let result = engine.eval_ast_with_scope::<Dynamic>(&mut scope, &ast);
        Ok((ast.clone_functions_only(), result?))
    });
    let mut new = Kept::default();
    // They come newest first, and an older one with the same name is out of reach.
    for (name, _, value) in scope.iter_raw().take(scope.len().saturating_sub(given)) {
        // What cannot be shown whole is too large to keep, or contains itself.
        if keeps && !new.variables.contains_key(name) && to_json(value).is_some() {
            new.variables.insert(name.to_owned(), value.clone());
        }
    }
    let (result, is_unit) = match result {
        Ok((functions, value)) => {
            new.functions = functions;
            let (is_unit, json) = (value.is_unit(), Json::default().convert(&value, 0));
            if to_json(&value).is_some() {
                new.last = value;
            }
            (Ok(json), is_unit)
        }
        Err(error) if matches!(error.unwrap_inner(), EvalAltResult::ErrorTerminated(..)) => {
            (Err("The script was stopped.".to_owned()), false)
        }
        Err(error) => (Err(error.to_string()), false),
    };
    let printed = std::mem::take(&mut *lock(&printed));
    Ended { result, is_unit, printed, kept: keeps.then_some(new) }
}

fn engine(settings: &Settings, bridge: &Bridge, printed: &Arc<Mutex<String>>) -> Engine {
    let mut engine = Engine::new();
    engine
        .set_max_operations(OPERATIONS)
        .set_max_call_levels(CALLS)
        .set_max_expr_depths(EXPRESSION_DEPTH, EXPRESSION_DEPTH)
        .set_max_variables(VARIABLES)
        .set_max_string_size(TEXT)
        .set_max_array_size(ENTRIES)
        .set_max_map_size(ENTRIES)
        // `import` would read files next to the bot.
        .set_module_resolver(DummyModuleResolver::new());
    let over = bridge.clone();
    // Asking for the time on every operation would take longer than the operations.
    engine.on_progress(move |count| (count % 256 == 0 && over.is_over()).then_some(Dynamic::UNIT));

    let keep = |printed: &Mutex<String>, text: &str| {
        let mut printed = lock(printed);
        if printed.len() + text.len() < PRINTED {
            printed.push_str(text);
            printed.push('\n');
        }
    };
    let (print, debug) = (printed.clone(), printed.clone());
    engine.on_print(move |text| keep(&print, text));
    engine.on_debug(move |text, _, position| keep(&debug, &format!("{position:?} {text}")));

    // The one that Rhai has cannot be stopped.
    let (whole, part) = (bridge.clone(), bridge.clone());
    engine.register_fn("sleep", move |seconds: i64| {
        whole.wait(sleep(Duration::from_secs(seconds.max(0).unsigned_abs())))
    });
    engine.register_fn("sleep", move |seconds: f64| {
        part.wait(sleep(Duration::try_from_secs_f64(seconds).unwrap_or_default()))
    });
    for setup in &settings.setup {
        setup(&mut engine);
    }
    engine
}

/// The `client` of a script.
#[derive(Clone)]
struct Bot;

/// The `rest` of a script.
#[derive(Clone)]
struct Rest;

/// The `cache` of a script.
#[derive(Clone)]
struct Cache;

/// Adds everything that reaches the bot.
fn with_bot<S: State>(mut engine: Engine, client: &Client<S>, bridge: &Bridge) -> Engine {
    engine
        .register_type_with_name::<Bot>("Client")
        .register_type_with_name::<Rest>("Rest")
        .register_type_with_name::<Cache>("Cache");

    let bot = client.clone();
    engine.register_get("id", move |_: &mut Bot| bot.application_id().to_string());
    let bot = client.clone();
    engine.register_get("user_id", move |_: &mut Bot| bot.user_id().to_string());
    let bot = client.clone();
    engine.register_fn("shards", move |_: &mut Bot| -> Dynamic {
        let shards = bot.shards().iter().map(|shard| {
            let ping = shard.latency.map(|latency| i64::try_from(latency.as_millis()).unwrap_or(i64::MAX));
            Dynamic::from_map(Map::from_iter([
                ("id".into(), i64::from(shard.id).into()),
                ("status".into(), format!("{:?}", shard.status).to_lowercase().into()),
                ("ping".into(), ping.map_or(Dynamic::UNIT, Dynamic::from)),
            ]))
        });
        shards.collect::<Vec<_>>().into()
    });
    let bot = client.clone();
    engine.register_fn("commands", move |_: &mut Bot| -> Dynamic {
        let names = bot.routes().into_iter().filter_map(|route| match route {
            RouteInfo::Command { name, .. } => Some(Dynamic::from(name.to_string())),
            _ => None,
        });
        names.collect::<Vec<_>>().into()
    });
    let bot = client.clone();
    engine.register_fn("stop", move |_: &mut Bot| bot.stop());

    let ask = Asker { client: client.clone(), bridge: bridge.clone() };
    for (name, method) in [
        ("get", Method::GET),
        ("post", Method::POST),
        ("put", Method::PUT),
        ("patch", Method::PATCH),
        ("delete", Method::DELETE),
    ] {
        let (plain, asker) = (ask.clone(), method.clone());
        engine.register_fn(name, move |_: &mut Rest, path: &str| plain.ask(asker.clone(), path, None));
        let with = ask.clone();
        engine.register_fn(name, move |_: &mut Rest, path: &str, data: Dynamic| {
            with.ask(method.clone(), path, Some(&data))
        });
    }

    let (bot, wait) = (client.clone(), bridge.clone());
    engine.register_fn("stats", move |_: &mut Cache| -> Fallible<Dynamic> {
        let stats = wait.wait(bot.cache().stats())?.into_iter();
        let entries = stats.map(|stats| (stats.resource.into(), whole_number(stats.entries)));
        Ok(Dynamic::from_map(entries.collect()))
    });
    let (bot, wait) = (client.clone(), bridge.clone());
    let get = move |name: &str, scope: Option<Dynamic>, id: Dynamic| -> Fallible<Dynamic> {
        let key = Key { scope: scope.map_or(Ok(0), |scope| number(&scope))?, id: number(&id)? };
        Ok(wait.wait(bot.cache().get_json(name, key))?.map_or(Dynamic::UNIT, from_json))
    };
    let scoped = get.clone();
    engine.register_fn("get", move |_: &mut Cache, name: &str, id: Dynamic| get(name, None, id));
    engine.register_fn("get", move |_: &mut Cache, name: &str, scope: Dynamic, id: Dynamic| {
        scoped(name, Some(scope), id)
    });
    let (bot, wait) = (client.clone(), bridge.clone());
    let list = move |name: &str, scope: u64| -> Fallible<Dynamic> {
        let found = wait.wait(bot.cache().list_json(name, scope))?;
        Ok(found.into_iter().take(ENTRIES).map(|(_, value)| from_json(value)).collect::<Vec<_>>().into())
    };
    let scoped = list.clone();
    engine.register_fn("list", move |_: &mut Cache, name: &str| list(name, 0));
    engine.register_fn("list", move |_: &mut Cache, name: &str, scope: Dynamic| scoped(name, number(&scope)?));
    let (bot, wait) = (client.clone(), bridge.clone());
    engine.register_fn("clear", move |_: &mut Cache| wait.wait(bot.cache().clear()));
    engine
}

struct Asker<S> {
    client: Client<S>,
    bridge: Bridge,
}

impl<S> Clone for Asker<S> {
    fn clone(&self) -> Self {
        Self { client: self.client.clone(), bridge: self.bridge.clone() }
    }
}

impl<S: State> Asker<S> {
    fn ask(&self, method: Method, path: &str, data: Option<&Dynamic>) -> Fallible<Dynamic> {
        let is_get = method == Method::GET;
        let mut request = self.client.api().request(method, path.to_owned());
        if let Some(data) = data {
            let data = to_json(data).ok_or("this value is nested too deep or too large to be sent")?;
            request = if is_get { request.query(data) } else { request.json(&data) };
        }
        let answer = self.bridge.wait(request.send::<Value>())?;
        answer.map(from_json).map_err(|error| error.to_string().into())
    }
}

fn whole_number(number: usize) -> Dynamic {
    i64::try_from(number).unwrap_or(i64::MAX).into()
}

/// An ID, which is a text in what Discord sends but easier to type as a number.
fn number(id: &Dynamic) -> Fallible<u64> {
    let number = match id.as_int() {
        Ok(id) => u64::try_from(id).ok(),
        Err(_) => id.as_immutable_string_ref().ok().and_then(|id| id.parse().ok()),
    };
    number.ok_or_else(|| "this is not an ID".into())
}

fn from_json(value: Value) -> Dynamic {
    match value {
        Value::Null => Dynamic::UNIT,
        Value::Bool(value) => value.into(),
        Value::Number(number) => match (number.as_i64(), number.as_f64()) {
            (Some(whole), _) => whole.into(),
            (None, Some(part)) => part.into(),
            (None, None) => Dynamic::UNIT,
        },
        Value::String(text) => text.into(),
        Value::Array(items) => items.into_iter().map(from_json).collect::<Vec<_>>().into(),
        Value::Object(fields) => {
            Dynamic::from_map(fields.into_iter().map(|(name, value)| (name.into(), from_json(value))).collect())
        }
    }
}

/// A value as JSON. `None` if a part would be missing.
fn to_json(value: &Dynamic) -> Option<Value> {
    let mut json = Json::default();
    let value = json.convert(value, 0);
    (!json.is_cut).then_some(value)
}

/// Turns values into JSON. Lists can contain themselves, so there is a limit on everything.
struct Json {
    left: usize,
    is_cut: bool,
}

impl Default for Json {
    fn default() -> Self {
        Self { left: VALUES, is_cut: false }
    }
}

impl Json {
    fn convert(&mut self, value: &Dynamic, depth: usize) -> Value {
        self.left = self.left.saturating_sub(1);
        if depth > DEEPEST || self.left == 0 {
            self.is_cut = true;
            return "…".into();
        }
        if value.is_unit() {
            Value::Null
        } else if let Ok(value) = value.as_bool() {
            value.into()
        } else if let Ok(value) = value.as_int() {
            value.into()
        } else if let Ok(value) = value.as_float() {
            Number::from_f64(value).map_or_else(|| value.to_string().into(), Value::Number)
        } else if let Ok(value) = value.as_char() {
            value.to_string().into()
        } else if let Ok(value) = value.as_immutable_string_ref() {
            value.as_str().into()
        } else if let Ok(items) = value.as_array_ref() {
            items.iter().map(|item| self.convert(item, depth + 1)).collect()
        } else if let Ok(fields) = value.as_map_ref() {
            fields.iter().map(|(name, value)| (name.to_string(), self.convert(value, depth + 1))).collect()
        } else if let Ok(bytes) = value.as_blob_ref() {
            format!("<{} bytes>", bytes.len()).into()
        } else if let Some(function) = value.read_lock::<FnPtr>() {
            format!("<function {}>", function.fn_name()).into()
        } else {
            format!("<{}>", value.type_name()).into()
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn values_survive_the_way_through_a_script() {
        let value = json!({ "a": [1, -2.5, "x", true, null], "b": { "c": [] } });
        assert_eq!(to_json(&from_json(value.clone())), Some(value));
        // Rhai has no unsigned numbers.
        assert_eq!(to_json(&from_json(json!(u64::MAX))), Some(json!(u64::MAX as f64)));
        assert_eq!(to_json(&f64::NAN.into()), Some(json!("NaN")));
        assert_eq!(to_json(&Dynamic::from(Bot)).unwrap().as_str().map(|text| text.starts_with('<')), Some(true));
    }

    #[test]
    fn values_that_are_too_much_are_cut() {
        let deep = (0..100).fold(Dynamic::UNIT, |inner, _| Dynamic::from_array(vec![inner]));
        assert_eq!(to_json(&deep), None);
        // Seven levels of ten entries are ten million values.
        let wide = (0..7).fold(Dynamic::from(1_i64), |inner, _| Dynamic::from_array(vec![inner.into_shared(); 10]));
        assert_eq!(to_json(&wide), None);
        let mut json = Json::default();
        assert!(json.convert(&wide, 0).is_array() && json.is_cut);
    }

    #[test]
    fn ids_can_be_texts_or_numbers() {
        assert_eq!(number(&"123456789012345678".into()).unwrap(), 123_456_789_012_345_678);
        assert_eq!(number(&5_i64.into()).unwrap(), 5);
        assert!(number(&"x".into()).is_err() && number(&(-1_i64).into()).is_err() && number(&true.into()).is_err());
    }
}
