"""Writes the plain Discord types and REST methods from spec/openapi.json.

Run `python spec/generate.py` after updating the spec, then `cargo fmt`.
Files it writes start with a note saying so; everything else is written by hand.
The tables in spec/config.py decide names, merges and types the spec does not state.
"""

import json
import pathlib
import re
import sys

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import config as cfg  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parent.parent
SPEC = json.loads((ROOT / "spec/openapi.json").read_text(encoding="utf8"))
SCHEMAS = SPEC["components"]["schemas"]
CORE = ROOT / "crates/kido-core/src"
NOTE = "// Written by spec/generate.py. Edit spec/config.py instead of this file.\n\n"
KEYWORDS = {"type": "kind", "match": "matches", "default": "is_default", "use": "usage"}
problems = []


def camel(name):
    parts = re.split(r"[^A-Za-z0-9]+", name)
    return "".join(p[:1].upper() + (p[1:].lower() if p.isupper() else p[1:]) for p in parts)


def words(name):
    return re.sub(r"_+", " ", re.sub(r"(?<=[a-z0-9])(?=[A-Z])", " ", name)).lower().strip()


def ref_name(schema):
    return schema["$ref"].rsplit("/", 1)[1] if "$ref" in schema else None


def variants(schema):
    """The non-null alternatives of a schema, and whether null is allowed."""
    options = schema.get("oneOf") or schema.get("anyOf")
    if options and not all("const" in o for o in options):
        rest = [o for o in options if o.get("type") != "null"]
        return rest, len(rest) != len(options)
    kind = schema.get("type")
    return [schema], isinstance(kind, list) and "null" in kind


def is_enum(schema):
    options = schema.get("oneOf") or []
    return bool(options) and all("const" in o for o in options)


def id_type(field):
    base = re.sub(r"s$", "", field)
    for suffix, rust in cfg.ID_SUFFIXES:
        if base.endswith(suffix):
            return rust
    problems.append(f"no id type for field {field}")
    return "AnyId"


def rust_type(schema, field, owner):
    override = cfg.FIELD_TYPES.get(f"{owner}.{field}")
    if override:
        return override
    options, _ = variants(schema)
    names = [ref_name(o) for o in options]
    if all(names):
        if names[0] == "SnowflakeType":
            return "%s" % (cfg.STRUCT_IDS.get(owner, "AnyId") if field == "id" else id_type(field))
        rust = {cfg.TYPE_NAMES.get(n) for n in names}
        if len(rust) == 1 and None not in rust:
            return rust.pop()
        if names[0] in ("Int53Type",):
            return "i64"
        if names[0] == "UInt32Type":
            return "u32"
        problems.append(f"{owner}.{field}: unmapped {names}")
        return "serde_json::Value"
    schema = next((o for o in options if o.get("type") in ("array", ["array", "null"])), options[0])
    if is_enum(schema):
        problems.append(f"{owner}.{field}: inline enum")
    kind = schema.get("type")
    if isinstance(kind, list):
        kind = next(k for k in kind if k != "null")
    if kind == "array":
        return f"Vec<{rust_type(schema.get('items', {}), field, owner)}>"
    if kind == "object":
        values = schema.get("additionalProperties")
        if values and values is not True:
            key = cfg.MAP_KEYS.get(field, "String")
            return f"HashMap<{key}, {rust_type(values, field, owner)}>"
        return "serde_json::Value"
    if schema.get("format") == "date-time":
        return "Timestamp"
    if field in cfg.FIELD_NAMES:
        return cfg.FIELD_NAMES[field]
    return {"string": "String", "integer": "u32", "number": "f64", "boolean": "bool", None: "serde_json::Value"}[kind]


def properties(schema):
    if "$ref" in schema:
        return properties(SCHEMAS[ref_name(schema)])
    if "allOf" in schema:
        merged, required = {}, set()
        for part in schema["allOf"]:
            fields, needed = properties(part)
            merged |= fields
            required |= needed
        return merged, required
    return {k: v for k, v in schema.get("properties", {}).items() if not k.startswith("files[")}, set(schema.get("required", []))


def merge(schemas):
    """Fields across several schemas. A field is required only if all of them require it."""
    fields, required, nullable = {}, None, set()
    for schema in schemas:
        props, needed = properties(schema)
        for name, value in props.items():
            fields.setdefault(name, value)
            if variants(value)[1]:
                nullable.add(name)
        needed = needed if required is None else required & needed
        required = needed
    return fields, required or set(), nullable


def rust_field(name):
    return KEYWORDS.get(name, name)


def struct(name, schemas, extra=(), sent=False, doc=None):
    fields, required, nullable = merge([SCHEMAS[s] for s in schemas])
    responses = [SCHEMAS[s] for s in schemas if s.endswith("Response")]
    if responses and len(responses) != len(schemas):
        # What Discord sends decides what is optional. Requests accept more than they need.
        _, required, nullable = merge(responses)
    lines = [f"/// {doc or 'Discord ' + words(name) + ' object.'}", f"pub struct {name} {{"]
    for field, schema in fields.items():
        if f"{name}.{field}" in cfg.SKIP_FIELDS:
            continue
        rust = rust_type(schema, field, name)
        plain = rust == "bool" or rust.startswith(("Vec<", "HashMap<"))
        if rust == "Present":
            lines.append('    #[serde(skip_serializing_if = "Present::is_unset")]')
            lines.append(f"    pub {field}: Present,")
            continue
        forced = f"{name}.{field}" in cfg.PLAIN_FIELDS
        optional = not forced and (field in nullable or (field not in required and not plain))
        if optional and not rust.startswith("Option<"):
            rust = f"Option<{rust}>"
        attrs = []
        if forced:
            attrs.append('deserialize_with = "crate::model::int::or_default"')
        if rust_field(field) != field:
            attrs.append(f'rename = "{field}"')
        if sent and rust.startswith("Option<"):
            attrs.append('skip_serializing_if = "Option::is_none"')
        if sent and rust.startswith("Vec<"):
            attrs.append('skip_serializing_if = "Vec::is_empty"')
        if attrs:
            lines.append(f"    #[serde({', '.join(attrs)})]")
        lines.append(f"    pub {rust_field(field)}: {rust},")
    for doc_line, field, rust in extra:
        lines.append(f"    /// {doc_line}")
        lines.append(f"    pub {field}: {rust},")
    return "object! {\n" + "\n".join(lines) + "\n}\n}\n"


def enum(name, schema_name, extra=()):
    schema = SCHEMAS[schema_name]
    values = [(o.get("title", str(o["const"])), o["const"]) for o in schema["oneOf"]]
    text = isinstance(values[0][1], str)
    names = cfg.VARIANT_NAMES.get(name, {})
    known = {v for _, v in values}
    values += [(t, v) for t, v in extra if v not in known]
    if not text:
        values.sort(key=lambda v: v[1])
    default = cfg.ENUM_DEFAULTS.get(name)
    if default is not None:
        values.sort(key=lambda v: v[1] != default)
    macro = "string_enum" if text else "int_enum"
    lines = [f"/// Discord {words(name)}.", f"pub enum {name} {{"]
    for title, value in values:
        variant = names.get(value) or camel(title)
        lines.append(f"    {variant} = {json.dumps(value)},")
    return f"{macro}! {{\n" + "\n".join(lines) + "\n}\n}\n"


def body(name, schemas, patch, doc, query=False):
    fields, required, nullable = merge(schemas)
    groups = {"required": [], "optional": [], "nullable": []}
    for field, schema in fields.items():
        if f"{name}.{field}" in cfg.SKIP_FIELDS:
            continue
        rust = rust_type(schema, field, name)
        group = "required" if field in required else "nullable" if patch and field in nullable else "optional"
        attr = f' = "{field}"' if rust_field(field) != field else ""
        if query and field in cfg.COMMA_LISTS:
            rust = rust.replace("Vec<", "CommaList<")
        groups[group].append(f"        {rust_field(field)}{attr}: {rust},")
    lines = [f"/// {doc}", f"pub struct {name} {{"]
    for group, entries in groups.items():
        lines.append(f"    {group} {{" + ("\n" + "\n".join(entries) + "\n    }" if entries else "}"))
    return "body! {\n" + "\n".join(lines) + "\n}\n}\n"


def operations():
    for path, item in SPEC["paths"].items():
        for method, op in item.items():
            if method in ("get", "post", "put", "patch", "delete"):
                yield method, path, op


def response_type(op, name):
    if name in cfg.RESPONSES:
        return cfg.RESPONSES[name]
    ok = {c: r for c, r in op["responses"].items() if c[0] == "2"}
    schemas = [next(iter(r["content"].values()))["schema"] for r in ok.values() if r.get("content")]
    if not schemas:
        return "()", "empty"
    options, _ = variants(schemas[0])
    rust = {rust_type(o, "", name) for o in options}
    if len(rust) != 1:
        problems.append(f"{name}: response {rust}")
    rust = rust.pop()
    return (f"Option<{rust}>", "optional") if "204" in ok else (rust, "json")


def body_schemas(op):
    content = op.get("requestBody", {}).get("content", {})
    if not content:
        return None
    schema = (content.get("application/json") or next(iter(content.values())))["schema"]
    return variants(schema)[0]


def method_name(op):
    return cfg.METHOD_NAMES.get(op["operationId"], op["operationId"])


def takes_user_token(op):
    return any("OAuth2" in option for option in op.get("security", []))


def scope(op):
    """The scope a user token needs, if the spec names exactly one."""
    scopes = next((option["OAuth2"] for option in op.get("security", []) if "OAuth2" in option), [])
    return scopes[0] if len(scopes) == 1 else None


def api():
    files, bodies, queries, for_users = {}, [], [], {}
    for name, (schema, doc) in cfg.PART_BODIES.items():
        bodies.append(body(name, [SCHEMAS[schema]], False, doc))
    for method, path, op in operations():
        name = method_name(op)
        group = cfg.GROUPS.get(path.split("/")[1], path.split("/")[1])
        if name in cfg.BY_HAND:
            continue
        user_only = op["operationId"] in cfg.USER_ONLY
        client = "UserHttp" if user_only else "Http"
        params = re.findall(r"\{(\w+)\}", path)
        args, values = [], []
        for param in params:
            rust = cfg.PATH_TYPES.get(param) or id_type(param)
            values.append(f"&{param}")
            args.append(f"{param}: {rust}")
        call = f'self.request(Method::{method.upper()}, "{path}", &[{", ".join(values)}])'
        schemas = body_schemas(op)
        if schemas is not None:
            if name in cfg.BODIES:
                rust = cfg.BODIES[name]
            elif schemas[0].get("type") == "array":
                item = schemas[0]["items"]
                rust = cfg.ARRAY_BODIES[name]
                bodies.append(body(rust, [item], method == "patch", f"One entry in the body of [`{client}::{name}`](crate::http::{client}::{name})."))
                rust = f"&[{rust}]"
            else:
                rust = cfg.BODY_NAMES.get(name) or camel(name)
                bodies.append(body(rust, schemas, method == "patch", f"Body of [`{client}::{name}`](crate::http::{client}::{name})."))
            # A plain text or a layout is a whole message.
            is_message = rust in ("CreateMessage", "EditMessage")
            args.append(f"body: impl Into<{rust}>" if is_message else f"body: {rust}")
            if rust in cfg.MESSAGE_BODIES:
                call += ".message(body.into())" if is_message else ".message(body)"
            else:
                call += ".body(body)" if rust.startswith("&") else ".body(&body)"
        query = [p for p in op.get("parameters", []) if p.get("in") == "query"]
        query_type = ""
        if query:
            rust = camel(name) + "Query"
            schema = {"properties": {p["name"]: p["schema"] for p in query}, "required": [p["name"] for p in query if p.get("required")]}
            queries.append(body(rust, [schema], False, f"Query of [`{client}::{name}`](crate::http::{client}::{name}).", query=True))
            query_type = f", {rust}"
            if schema["required"]:
                args.append(f"query: {rust}")
                call += ".query(query)"
        rust, decode = response_type(op, name)
        call += f".{decode}()"
        doc = [f"/// {words(name).capitalize()}.", "///", f"/// `{method.upper()} {path}`"]
        if query_type and "query: " not in " ".join(args):
            doc += ["///", f"/// Optional parameters: [`{camel(name)}Query`], passed with [`Request::query`]."]
        if name in cfg.DEPRECATED:
            doc.append(f'#[deprecated(note = "{cfg.DEPRECATED[name]}")]')
        signature = f"pub fn {name}(&self{''.join(', ' + a for a in args)}) -> Request<{rust}{query_type}>"
        if not user_only:
            files.setdefault(group, []).append("\n".join(doc) + f"\n{signature} {{\n{call}\n}}\n")
        if takes_user_token(op):
            if needed := scope(op):
                doc += ["///", f"/// Needs the `{needed}` scope."]
            if user_only:
                call = call.replace("self.request", "self.0.request", 1)
            else:
                call = f"self.0.{name}({', '.join(a.split(':')[0] for a in args)})"
            for_users.setdefault(group, []).append("\n".join(doc) + f"\n{signature} {{\n{call}\n}}\n")
    return files, bodies, queries, for_users


def write(path, text):
    target = CORE / path
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(NOTE + text, encoding="utf8", newline="\n")


def main():
    for module, structs in cfg.STRUCTS.items():
        for name, options in structs.items():
            for schema in options["from"]:
                cfg.TYPE_NAMES.setdefault(schema, name)
    for name, options in cfg.ENUMS.items():
        cfg.TYPE_NAMES[options["from"]] = name

    for module, structs in cfg.STRUCTS.items():
        out = []
        for name, options in cfg.ENUMS.items():
            if options["module"] == module:
                out.append(enum(name, options["from"], options.get("extra", ())))
        for name, options in structs.items():
            out.append(struct(name, options["from"], options.get("extra", ()), options.get("sent", False), options.get("doc")))
        write(f"model/types/{module}.rs", "use super::*;\n\n" + "\n".join(out))

    modules = sorted(cfg.STRUCTS)
    write("model/types/mod.rs", "use super::*;\n\n" + "\n".join(f"mod {m};" for m in modules) + "\n\n" + "\n".join(f"pub use {m}::*;" for m in modules) + "\n")
    files, bodies, queries, for_users = api()
    for group in sorted({*files, *for_users}):
        impls = [(client, found[group]) for client, found in (("Http", files), ("UserHttp", for_users)) if group in found]
        text = "\n".join(f"impl {client} {{\n" + "\n".join(methods) + "}\n" for client, methods in impls)
        write(f"http/api/{group}.rs", "use super::*;\n\n" + text)
    write("http/api/mod.rs", "use hyper::Method;\n\nuse super::request::Builder;\nuse super::{Http, Request, Search, UserHttp};\nuse crate::model::{*, body::*, query::*};\nuse bytes::Bytes;\nuse std::collections::HashMap;\n\n" + "\n".join(f"mod {g};" for g in sorted({*files, *for_users, "by_hand"})) + "\n")
    write("model/body/generated.rs", "use super::*;\n\n" + "\n".join(bodies))
    write("model/query.rs", "//! Query parameters for REST requests.\n\nuse super::body::CommaList;\nuse super::*;\n\n" + "\n".join(queries))
    for problem in problems:
        print(problem)
    print(sum(len(m) for m in files.values()), "methods,", sum(len(m) for m in for_users.values()), "with a user token")


main()
