//! `sql`, `redis`, `cache` and `cmd`.

use std::collections::BTreeSet;
use std::sync::Arc;

use kido::Result;
use kido::client::RouteInfo;
use kido::handler::State;
use kido::model::{CommandType, GuildId};
use serde_json::Value;

use crate::BoxFuture;
use crate::mode::{Mode, ModeContext, Output, RedisAdapter, SqlAdapter};
use crate::parse::{first_word, words};
use crate::text::{counted, table, table_of, truncate};

const ROWS: usize = 50;
const COLUMNS: usize = 12;
const CELL: usize = 40;

type Ask<T> = Arc<dyn Fn(T) -> BoxFuture<'static, Result<Value>> + Send + Sync>;

#[derive(Default)]
pub(crate) struct Adapters {
    sql: Option<Ask<String>>,
    redis: Option<Ask<Vec<String>>>,
}

impl Adapters {
    pub fn set_sql(&mut self, adapter: impl SqlAdapter) {
        let adapter = Arc::new(adapter);
        self.sql = Some(Arc::new(move |query| {
            let adapter = adapter.clone();
            Box::pin(async move { adapter.query(&query).await })
        }));
    }

    pub fn set_redis(&mut self, adapter: impl RedisAdapter) {
        let adapter = Arc::new(adapter);
        self.redis = Some(Arc::new(move |words| {
            let adapter = adapter.clone();
            Box::pin(async move { adapter.command(words).await })
        }));
    }
}

pub(crate) fn modes<S: State>(adapters: Adapters) -> Vec<Mode<S>> {
    let Adapters { sql, redis } = adapters;
    vec![
        Mode::new("sql", "Run a query", move |ctx| {
            let sql = sql.clone();
            async move { run_sql(&ctx, sql).await }
        })
        .usage("sql <query>")
        .example("sql select id, name from guilds limit 5"),
        Mode::new("redis", "Run a Redis command", move |ctx| {
            let redis = redis.clone();
            async move {
                let Some(redis) = redis else { return Ok(missing("redis", "RedisAdapter")) };
                match words(ctx.input()) {
                    words if words.is_empty() => Ok(Output::code("Usage: redis <command> [arguments]").failed()),
                    words => Ok(Output::value(redis(words).await?)),
                }
            }
        })
        .usage("redis <command> [arguments]")
        .example("redis get guild:123:prefix"),
        Mode::new("cache", "Show how much is in the cache, or empty it", cache)
            .usage("cache [clear]")
            .example("cache clear"),
        Mode::new("cmd", "List the commands of the bot, or register them again", commands)
            .alias("commands")
            .usage("cmd [sync [guild ID]]")
            .example("cmd sync 123456789012345678"),
    ]
}

fn missing(mode: &str, adapter: &str) -> Output {
    Output::code(format!(
        "There is no connection for this mode. Implement `gyo::{adapter}` and pass it to `Gyo::builder().{mode}(..)`."
    ))
    .failed()
}

async fn run_sql<S: State>(ctx: &ModeContext<S>, sql: Option<Ask<String>>) -> Result<Output> {
    let Some(sql) = sql else { return Ok(missing("sql", "SqlAdapter")) };
    if ctx.input().is_empty() {
        return Ok(Output::code("Usage: sql <query>").failed());
    }
    let answer = sql(ctx.input().to_owned()).await?;
    Ok(rows(&answer, |text| ctx.redact(text)).unwrap_or_else(|| Output::value(answer)))
}

/// A list of objects as a table. `None` if it is something else or has too many columns.
fn rows(answer: &Value, hide: impl Fn(&str) -> String) -> Option<Output> {
    let rows: Vec<_> = answer.as_array()?.iter().map(Value::as_object).collect::<Option<_>>()?;
    let status = counted(rows.len(), "row");
    if rows.is_empty() {
        return Some(Output::code("(no rows)").status(status));
    }
    let mut seen = BTreeSet::new();
    let names: Vec<&String> = rows.iter().flat_map(|row| row.keys()).filter(|&name| seen.insert(name)).collect();
    if names.len() > COLUMNS {
        return None;
    }
    let cell = |value: Option<&Value>| {
        let text = match value {
            None | Some(Value::Null) => return "NULL".to_owned(),
            Some(Value::String(text)) => text.split_whitespace().collect::<Vec<_>>().join(" "),
            Some(other) => other.to_string(),
        };
        // Hidden before it is cut, because half a secret is not recognized.
        truncate(&hide(&text), CELL)
    };
    let shown = rows.iter().take(ROWS).map(|row| names.iter().map(|name| cell(row.get(*name))).collect());
    let mut text = table_of(names.iter().map(|name| name.to_string()).collect(), shown.collect());
    if rows.len() > ROWS {
        text.push_str(&format!("\n… {} more", counted(rows.len() - ROWS, "row")));
    }
    Some(Output::code(text).status(status))
}

async fn cache<S: State>(ctx: ModeContext<S>) -> Result<Output> {
    let cache = ctx.client().cache();
    if ctx.input() == "clear" {
        cache.clear().await;
        return Ok(Output::code("The cache is empty now. It fills up again with new events."));
    }
    let stats = cache.stats().await;
    if stats.is_empty() {
        return Ok(Output::code("This bot has no cache."));
    }
    let rows = stats.into_iter().map(|stats| {
        let name = stats.projection.rsplit("::").next().unwrap_or(stats.projection);
        let found = match stats.hits + stats.misses {
            0 => "-".to_owned(),
            reads => format!("{} % of {reads}", stats.hits * 100 / reads),
        };
        [stats.resource.to_owned(), name.to_owned(), stats.entries.to_string(), found]
    });
    Ok(Output::code(table(["resource", "kept as", "entries", "found"], rows.collect())))
}

async fn commands<S: State>(ctx: ModeContext<S>) -> Result<Output> {
    let (word, guild) = first_word(ctx.input());
    if word == "sync" {
        let guild = match guild {
            "" => None,
            guild => Some(guild.parse::<GuildId>().map_err(|_| "that is not the ID of a guild")?),
        };
        ctx.client().register_commands(guild).await?;
        return Ok(Output::code("Discord knows the commands now."));
    }
    let mut rows: Vec<_> = ctx.client().routes().into_iter().filter_map(command_row).collect();
    rows.sort();
    if rows.is_empty() {
        return Ok(Output::code("This bot has no commands."));
    }
    let status = counted(rows.len(), "command");
    Ok(Output::code(table(["name", "kind", "where", "prefix"], rows)).status(status))
}

fn command_row(route: RouteInfo) -> Option<[String; 4]> {
    let RouteInfo::Command { name, kind, guild, prefix, slash, .. } = route else { return None };
    let kind = match kind {
        CommandType::Chat if !slash => "prefix",
        CommandType::Chat => "slash",
        CommandType::User => "user menu",
        CommandType::Message => "message menu",
        CommandType::PrimaryEntryPoint => "entry point",
        _ => "other",
    };
    let place = guild.map_or("everywhere".to_owned(), |guild| format!("guild {guild}"));
    Some([name.to_owned(), kind.to_owned(), place, if prefix { "yes" } else { "no" }.to_owned()])
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::mode::Body;

    fn text(answer: Value) -> Option<String> {
        match rows(&answer, |text| text.replace("supersecret", "[redacted]"))?.body {
            Body::Code(text) => Some(text),
            _ => None,
        }
    }

    #[test]
    fn rows_become_a_table() {
        let answer = json!([{ "id": 1, "name": "alpha\nbeta" }, { "id": 2, "name": null, "tags": [1] }]);
        assert_eq!(
            text(answer).unwrap(),
            "id  name        tags\n──  ──────────  ────\n1   alpha beta  NULL\n2   NULL        [1]"
        );
        assert_eq!(text(json!([])).unwrap(), "(no rows)");
        assert_eq!(text(json!({ "changed": 1 })), None);
        assert_eq!(text(json!([1, 2])), None);
        let many = vec![json!({ "id": 1 }); 60];
        assert!(text(json!(many)).unwrap().ends_with("… 10 rows more"));
    }

    #[test]
    fn a_cut_cell_never_ends_in_half_a_secret() {
        let answer = json!([{ "a": format!("{}supersecret", "x".repeat(35)) }]);
        assert!(!text(answer).unwrap().contains("super"));
    }
}
