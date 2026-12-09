#!/usr/bin/env python3
"""Generate crates/sages/src/settings.rs from the Kotlin AppSettings definition.

Reads:
  /tmp/opencode/Mages/shared/src/commonMain/kotlin/org/mlm/mages/settings/SettingsDefinition.kt
  /tmp/opencode/Mages/shared/src/commonMain/kotlin/org/mlm/mages/settings/MagesSettingsKeys.kt
  /tmp/opencode/Mages/shared/src/commonMain/kotlin/org/mlm/mages/settings/SettingsStringResourceProvider.kt

Emits a Rust module with:
  - the enums used by AppSettings fields
  - a Settings struct (serde defaults matching the Kotlin defaults)
  - CATEGORIES and ROWS descriptor tables for the auto-generated settings UI
Android-only and Web-only rows are dropped (desktop = JVM platform).
"""

import re
import sys
from pathlib import Path

SETTINGS_DIR = Path("/tmp/opencode/Mages/shared/src/commonMain/kotlin/org/mlm/mages/settings")
DEFINITION = (SETTINGS_DIR / "SettingsDefinition.kt").read_text()
PROVIDER = (SETTINGS_DIR / "SettingsStringResourceProvider.kt").read_text()
KEYS_KT = (SETTINGS_DIR / "MagesSettingsKeys.kt").read_text()

# --- constant value map (name -> "mages.settings...." string) ---
const_values = dict(re.findall(r'const val (\w+) = "([^"]+)"', KEYS_KT))

# --- l10n key map (MagesSettingsKeys.NAME -> Res.string.name / Res.array.name) ---
name_map = {}
for const_name, res_kind, res_name in re.findall(
    r"MagesSettingsKeys\.(\w+)\s+to Res\.(string|array)\.(\w+)", PROVIDER
):
    name_map[const_name] = res_name

def l10n_key(const_name: str) -> str:
    return name_map.get(const_name, const_values.get(const_name, f"MISSING_{const_name}"))

# --- category order (object declarations with @CategoryDefinition order = n) ---
categories = re.findall(
    r"@CategoryDefinition\(order = (\d+), titleKey = MagesSettingsKeys\.(\w+)\)\s*\nobject (\w+)",
    DEFINITION,
)
categories.sort(key=lambda c: int(c[0]))

# --- enum definitions ---
enum_src = DEFINITION
enum_blocks = re.findall(r"@Serializable\s*\nenum class (\w+)", enum_src)
enums = {}
for m in re.finditer(r"@Serializable\s*\n(?:enum class (\w+)\s*(?:\(val languageTag:[^)]*\)\s*)?\{([^}]+)\})", enum_src):
    name, body = m.group(1), m.group(2)
    variants = []
    for line in body.splitlines():
        line = line.strip().rstrip(",")
        line = re.sub(r"\(.*\)$", "", line).strip()
        if not line or line.startswith("//"):
            continue
        variants.append(line)
    if variants:
        enums[name] = variants
enums["AppLanguage"] = [
    "System", "English", "Spanish", "Arabic", "Czech", "German", "Greek", "Persian",
    "Finnish", "French", "Croatian", "Hungarian", "Indonesian", "Italian", "Hebrew",
    "Japanese", "Korean", "Dutch", "Polish", "Portuguese", "Russian", "Swedish", "Turkish",
    "Ukrainian", "Vietnamese", "ChineseSimplified", "ChineseTraditional",
]

# --- field blocks ---
# split on @Setting( boundaries
blocks = re.split(r"@Setting\(", DEFINITION)[1:]
skipped_commented = 0
rows = []
for block in blocks:
    # find the annotated val (may be preceded by comment lines or @ActionHandler)
    m_val = re.search(r"(?:^|\n)(//\s*)?\s*val (\w+): ([\w<>]+) = (.*),", block)
    if not m_val:
        continue
    if m_val.group(1):
        skipped_commented += 1
        continue
    name, typ, default = m_val.group(2), m_val.group(3), m_val.group(4).strip()

    ann = block[: m_val.start()]

    def ann_get(key):
        m = re.search(rf"{key} = (?:MagesSettingsKeys\.(\w+)|\"([^\"]*)\"|([\d.]+f?)|(true|false)|\w+::class)", ann)
        if not m:
            return None
        for g in m.groups():
            if g is not None:
                return g
        return None

    def ann_list(key):
        m = re.search(rf"{key} = \[([^\]]*)\]", ann)
        if not m:
            return []
        raw = [x.strip() for x in m.group(1).split(",") if x.strip()]
        cleaned = []
        for item in raw:
            if len(item) >= 2 and item.startswith('"') and item.endswith('"'):
                cleaned.append(item[1:-1])
            else:
                cleaned.append(item)
        return cleaned

    category = None
    mcat = re.search(r"category = (\w+)::class", ann)
    if mcat:
        category = mcat.group(1)
    control = ann_get("type")
    mtype = re.search(r"type = (\w+)::class", ann)
    control = mtype.group(1) if mtype else "Toggle"
    title_key = name_map.get((ann_get("titleKey") or ""), None)
    desc_key = name_map.get((ann_get("descriptionKey") or ""), None) if ann_get("descriptionKey") else None
    options_key = name_map.get((ann_get("optionsKey") or ""), None) if ann_get("optionsKey") else None
    options = ann_list("options")
    platforms = ann_list("platforms")
    options_count = len(options)
    m_min = re.search(r"min = ([\d.]+)f?", ann)
    m_max = re.search(r"max = ([\d.]+)f?", ann)
    m_step = re.search(r"step = ([\d.]+)f?", ann)
    m_dep = re.search(r"dependsOn = \"(\w+)\"", ann)
    m_depv = re.search(r"dependsOnValue = \"([^\"]+)\"", ann)
    action = None
    m_act = re.search(r"@ActionHandler\((\w+)::class\)", block)
    if m_act:
        action = m_act.group(1)

    platform_tags = [p.replace("SettingPlatform.", "") for p in platforms]
    # desktop = JVM; drop rows restricted to other platforms
    if platform_tags and "JVM" not in platform_tags:
        continue
    if category is None:
        # non-@Setting fields (e.g. elementCallUrl): keep in struct, hide from UI
        pass

    rows.append({
        "name": name,
        "typ": typ,
        "default": default,
        "category": category,
        "control": control,
        "title_key": title_key,
        "desc_key": desc_key,
        "options": options,
        "options_key": options_key,
        "options_count": options_count,
        "min": m_min.group(1) if m_min else None,
        "max": m_max.group(1) if m_max else None,
        "step": m_step.group(1) if m_step else None,
        "depends_on": m_dep.group(1) if m_dep else None,
        "depends_on_value": m_depv.group(1) if m_depv else None,
        "action": action,
        "platforms": platform_tags,
    })

def rust_type(typ: str) -> str:
    return {
        "Boolean": "bool",
        "Int": "i64",
        "Long": "i64",
        "Float": "f64",
        "String": "String",
        "Set<String>": "Vec<String>",
        "Unit": "()",
    }.get(typ, typ)

def rust_default(typ: str, default: str) -> str:
    if typ == "Boolean":
        return default
    if typ in ("Int", "Long"):
        return default
    if typ == "Float":
        d = default.rstrip("f")
        return d if "." in d else d + ".0"
    if typ == "String":
        body = default.strip('"')
        return f'"{body}".to_string()'
    if typ == "Set<String>":
        m = re.findall(r"AUTO_DOWNLOAD_\w+", default)
        mapping = {
            "AUTO_DOWNLOAD_WIFI": "Wi-Fi",
            "AUTO_DOWNLOAD_MOBILE": "Mobile data",
            "AUTO_DOWNLOAD_ROAMING": "Roaming",
        }
        items = ", ".join(f'"{mapping[x]}".to_string()' for x in m)
        return f"vec![{items}]"
    if typ == "Unit":
        return "()"
    # enum default e.g. ThemeMode.System
    return default.replace(".", "::")

def snake(name: str) -> str:
    name = re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", name)
    name = re.sub(r"([A-Za-z])([0-9])", r"\1_\2", name)
    name = re.sub(r"([0-9])([A-Za-z])", r"\1_\2", name)
    return name.lower()

# --- emit ---
out = []
out.append("""// Generated by tools/gen_settings.py from Mages SettingsDefinition.kt. Do not edit.

use serde::{Deserialize, Serialize};

fn de_developer_log_level<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(match value {
        serde_json::Value::String(text) => text,
        serde_json::Value::Number(number) => match number.as_f64() {
            Some(0.0) => "Verbose".to_string(),
            Some(1.0) => "Debug".to_string(),
            Some(3.0) => "Warn".to_string(),
            Some(4.0) => "Error".to_string(),
            Some(5.0) => "Assert".to_string(),
            _ => "Info".to_string(),
        },
        _ => "Info".to_string(),
    })
}

fn de_developer_trace_log_packs<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(match value {
        serde_json::Value::String(text) => text,
        serde_json::Value::Bool(true) => {
            "event_cache,send_queue,timeline,notification_client,sync_profiling,latest_events,sync,crypto,sliding_sync,sso_login"
                .to_string()
        }
        _ => String::new(),
    })
}
""")

for name, variants in sorted(enums.items(), key=lambda kv: kv[0]):
    variants = ",\n    ".join(variants)
    out.append(f"#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]\npub enum {name} {{\n    {variants}\n}}\n")

for order, const_name, obj in categories:
    l10n = l10n_key(const_name)
    out.append(f'pub const CATEGORY_{obj.upper()}: &str = "{l10n}";\n')
out.append("\n")

out.append("pub const CATEGORIES: &[(&str, &str)] = &[\n")
for order, const_name, obj in categories:
    l10n = l10n_key(const_name)
    out.append(f'    ("{l10n}", "{obj}"),\n')
out.append("];\n\n")

out.append("#[derive(Clone, Serialize, Deserialize)]\n#[serde(default)]\npub struct Settings {\n")
# non-@Setting persisted fields (internal state saved in the same file); kept in the struct, hidden from the UI
EXTRA_PERSISTED = [
    ("developerMode", "Boolean", "false"),
    ("developerLogLevel", "String", '"Info".to_string()'),
    ("developerTraceLogPacks", "String", "String::new()"),
    ("messageMenuOrder", "String", '"".to_string()'),
    ("quickReactions", "String", '"".to_string()'),
    ("lastOpenedRoomId", "Option<String>", "None"),
    ("roomDraftsJson", "String", '"".to_string()'),
    ("searchHistoryJson", "String", '"".to_string()'),
    ("spaceNotificationScopesJson", "String", '"".to_string()'),
]

struct_rows = [r for r in rows if r["typ"] != "Unit"]
for name, typ, _ in EXTRA_PERSISTED:
    struct_rows.append({"name": name, "typ": typ, "default": None})
for r in struct_rows:
    if snake(r["name"]) == "developer_log_level":
        out.append('    #[serde(default, deserialize_with = "de_developer_log_level")]\n')
    if snake(r["name"]) == "developer_trace_log_packs":
        out.append('    #[serde(default, deserialize_with = "de_developer_trace_log_packs")]\n')
    out.append(f"    pub {snake(r['name'])}: {rust_type(r['typ'])},\n")
out.append("}\n\nimpl Default for Settings {\n    fn default() -> Self {\n        Self {\n")
for r in struct_rows:
    if r["default"] is None:
        default = {n: d for n, _, d in EXTRA_PERSISTED}[r["name"]]
    else:
        default = rust_default(r["typ"], r["default"])
    out.append(f"            {snake(r['name'])}: {default},\n")
out.append("        }\n    }\n}\n\n")

out.append("""#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SettingControl {
    Toggle,
    Dropdown,
    MultiDropdown,
    Slider,
    Time,
    Text,
    Button,
}

pub struct SettingRow {
    pub id: &'static str,
    pub category: &'static str,
    pub title_key: &'static str,
    pub description_key: Option<&'static str>,
    pub control: SettingControl,
    pub options_key: Option<&'static str>,
    pub inline_options: Option<&'static [&'static str]>,
    pub options_count: usize,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub depends_on: Option<(&'static str, Option<&'static str>)>,
    pub action: Option<&'static str>,
}

pub const ROWS: &[SettingRow] = &[
""")

def control_variant(r) -> str:
    if r["typ"] == "Set<String>":
        return "MultiDropdown"
    return {
        "Toggle": "Toggle",
        "Dropdown": "Dropdown",
        "Slider": "Slider",
        "TimePickerType": "Time",
        "Button": "Button",
        "Text": "Text",
    }.get(r["control"], "Text")

for r in rows:
    if r["category"] is None:
        continue
    cat = {
        "Account": "CATEGORY_ACCOUNT",
        "Appearance": "CATEGORY_APPEARANCE",
        "Timeline": "CATEGORY_TIMELINE",
        "Notifications": "CATEGORY_NOTIFICATIONS",
        "Privacy": "CATEGORY_PRIVACY",
        "Calls": "CATEGORY_CALLS",
        "Storage": "CATEGORY_STORAGE",
        "Advanced": "CATEGORY_ADVANCED",
    }.get(r["category"] or "Account", "CATEGORY_ACCOUNT")
    title = r["title_key"] or f"MISSING_{r['name']}"
    desc = f'Some("{r["desc_key"]}")' if r["desc_key"] else "None"
    opts = f'Some("{r["options_key"]}")' if r["options_key"] else "None"
    dep = (
        f'Some(("{snake(r["depends_on"])}", '
        + (f'Some("{r["depends_on_value"]}")' if r["depends_on_value"] else 'None')
        + '))'
    ) if r["depends_on"] else "None"
    act = f'Some("{r["action"]}")' if r["action"] else "None"
    def as_float(x: str) -> str:
        return x if "." in x else x + ".0"

    mn = as_float(r["min"]) if r["min"] is not None else "0.0"
    mx = as_float(r["max"]) if r["max"] is not None else "1.0"
    st = as_float(r["step"]) if r["step"] is not None else "1.0"
    inline = None
    if r["options"] and not r["options_key"]:
        escaped = ", ".join('"' + o.replace('"', '\\"') + '"' for o in r["options"])
        inline = f"Some(&[{escaped}])"
    out.append(
        f'    SettingRow {{ id: "{snake(r["name"])}", category: {cat}, title_key: "{title}", '
        f'description_key: {desc}, control: SettingControl::{control_variant(r)}, options_key: {opts}, inline_options: {inline or "None"}, '
        f'options_count: {r["options_count"]}, min: {mn}, max: {mx}, step: {st}, depends_on: {dep}, action: {act} }},\n'
    )
out.append("];\n")

Path(sys.argv[1]).write_text("".join(out))
print(f"enums={len(enums)} categories={len(categories)} rows={len(rows)} fields={len(struct_rows)} commented_skipped={skipped_commented}")
missing = [r["name"] for r in rows if r["title_key"] is None and r["category"] is not None]
if missing:
    print("MISSING TITLE KEYS:", ", ".join(missing))
