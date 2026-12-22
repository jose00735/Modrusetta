//! Horizon opens a world only when every loot table, advancement, recipe and the like in it is right: one file naming
//! something no code registered stops the whole world (`registry_graph.rs` and `recipe_sources.rs` in its source).
//! A converted mod's Java is gone, so what that code registered is gone too. This leaves out the files that would
//! trip over it, and those that need them, until what remains is whole.
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    io::Read,
};

pub type Files = BTreeMap<String, Vec<u8>>;

/// What was changed so that worlds open.
#[derive(Debug, Default, PartialEq)]
pub struct Settled {
    /// Files left out, each with why.
    pub dropped: Vec<(String, String)>,
    /// Blocks whose own loot table was left out: they drop themselves.
    pub plain_drops: usize,
}

type Check = Result<(), String>;

/// The game's own ids that both 26.3 and 26.4.1 have, by registry, without `minecraft:`.
struct Vanilla(HashMap<String, HashSet<String>>);

impl Vanilla {
    fn load() -> Self {
        let bytes = include_bytes!("../assets/vanilla-ids.zip");
        let mut text = String::new();
        zip::ZipArchive::new(std::io::Cursor::new(&bytes[..]))
            .and_then(|mut z| Ok(z.by_index(0)?.read_to_string(&mut text)?))
            .expect("the id list is part of the program");
        let row = |l: &str| l.split_once('\t').map(|(r, ids)| (r.to_owned(), ids.split(' ').map(str::to_owned).collect()));
        Self(text.lines().filter_map(row).collect())
    }

    fn has(&self, registry: &str, id: &str) -> bool {
        id.strip_prefix("minecraft:").is_some_and(|id| self.0.get(registry).is_some_and(|r| r.contains(id)))
    }

    fn anywhere(&self, id: &str) -> bool {
        id.strip_prefix("minecraft:").is_some_and(|id| self.0.values().any(|r| r.contains(id)))
    }
}

/// `stone` and `:stone` are `minecraft:stone`. `None` when it can't be an id.
fn full(id: &str) -> Option<String> {
    let (ns, path) = id.split_once(':').unwrap_or(("", id));
    let ok = |s: &str, extra: &str| s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || extra.contains(c));
    (ok(ns, "_-.") && ok(path, "_-./")).then(|| format!("{}:{path}", if ns.is_empty() { "minecraft" } else { ns }))
}

/// `data/<ns>/<rest>`
fn split(name: &str) -> Option<(&str, &str)> {
    name.strip_prefix("data/")?.split_once('/')
}

/// The registries Horizon binds as one graph, by folder.
const GRAPH: [&str; 7] =
    ["predicate", "item_modifier", "loot_table", "context_float_provider", "context_int_provider", "slot_source", "advancement"];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Predicate,
    Modifier,
    Table,
    Float,
    Int,
    Slots,
    Advancement,
}

impl Kind {
    const ALL: [Self; 7] = [Self::Predicate, Self::Modifier, Self::Table, Self::Float, Self::Int, Self::Slots, Self::Advancement];

    fn folder(self) -> &'static str {
        GRAPH[Self::ALL.iter().position(|k| *k == self).unwrap_or_default()]
    }

    fn types(self) -> Option<&'static str> {
        Some(match self {
            Self::Predicate => "loot_condition_type",
            Self::Modifier => "loot_function_type",
            Self::Slots => "slot_source_type",
            Self::Int => "context_int_provider_type",
            Self::Float => "context_float_provider_type",
            Self::Table | Self::Advancement => return None,
        })
    }
}

/// `(kind, id)` of a file in the graph, and whether it is a tag of that kind.
fn element(name: &str) -> Option<(Kind, String, bool)> {
    let (ns, rest) = split(name)?;
    let (rest, tag) = rest.strip_prefix("tags/").map_or((rest, false), |r| (r, true));
    Kind::ALL.into_iter().find_map(|k| {
        let path = rest.strip_prefix(k.folder())?.strip_prefix('/')?.strip_suffix(".json")?;
        Some((k, format!("{ns}:{path}"), tag))
    })
}

struct Checker<'a> {
    vanilla: &'a Vanilla,
    items: &'a HashSet<String>,
    /// The mod's own elements: `(folder, id, is a tag)`.
    own: &'a HashSet<(&'static str, String, bool)>,
    /// What the file being read refers to and Horizon follows.
    uses: Vec<(&'static str, String, bool)>,
}

fn kind_of(v: &Value) -> &str {
    let t = v["type"].as_str().unwrap_or("");
    t.strip_prefix("minecraft:").unwrap_or(t)
}

impl Checker<'_> {
    fn known(&self, v: &Value, key: &str, registry: &str) -> Check {
        let name = v.get(key).and_then(Value::as_str).ok_or_else(|| format!("it has no {key}"))?;
        let id = full(name).ok_or_else(|| format!("{name} isn't an id"))?;
        if self.vanilla.has(registry, &id) { Ok(()) } else { Err(format!("nothing registers {id}")) }
    }

    fn item(&self, name: &str) -> Check {
        let id = full(name).ok_or_else(|| format!("{name} isn't an id"))?;
        if id != "minecraft:air" && (self.items.contains(&id) || self.vanilla.has("item", &id)) {
            Ok(())
        } else {
            Err(format!("there is no item {id}"))
        }
    }

    fn need(v: &Value, keys: &[&str]) -> Check {
        keys.iter().find(|k| v.get(**k).is_none_or(Value::is_null)).map_or(Ok(()), |k| Err(format!("{} has no {k}", kind_of(v))))
    }

    fn refer(&mut self, name: &str, kind: Kind) -> Check {
        let tag = name.starts_with('#');
        let id = full(name.trim_start_matches('#')).ok_or_else(|| format!("{name} isn't an id"))?;
        let key = (kind.folder(), id, tag);
        if self.own.contains(&key) {
            self.uses.push(key);
            return Ok(());
        }
        let registry = if tag { format!("tag/{}", kind.folder()) } else { kind.folder().to_owned() };
        if self.vanilla.has(&registry, &key.1) { Ok(()) } else { Err(format!("it needs {} {name}, which isn't there", kind.folder())) }
    }

    fn holder(&mut self, v: &Value, kind: Kind) -> Check {
        match v {
            Value::String(name) if !name.starts_with('#') => self.refer(name, kind),
            Value::Array(all) if matches!(kind, Kind::Modifier | Kind::Slots) => all.iter().try_for_each(|x| self.holder(x, kind)),
            _ => self.value(v, kind),
        }
    }

    fn field(&mut self, v: &Value, key: &str, kind: Kind) -> Check {
        v.get(key).map_or(Ok(()), |x| self.holder(x, kind))
    }

    fn set(&mut self, v: &Value, kind: Kind) -> Check {
        match v {
            Value::String(name) => self.refer(name, kind),
            Value::Array(all) => all.iter().try_for_each(|x| self.holder(x, kind)),
            Value::Null => Ok(()),
            _ => self.holder(v, kind),
        }
    }

    fn range(&mut self, v: &Value, kind: Kind) -> Check {
        if v.is_string() || v.get("type").is_some() {
            return self.holder(v, kind);
        }
        self.field(v, "min", kind)?;
        self.field(v, "max", kind)
    }

    fn value(&mut self, v: &Value, kind: Kind) -> Check {
        if matches!(kind, Kind::Int | Kind::Float) && v.is_number() {
            return Ok(());
        }
        if !v.is_object() {
            return Err(format!("a {} is malformed", kind.folder()));
        }
        if let Some(types) = kind.types() {
            self.known(v, "type", types)?;
        }
        match kind {
            Kind::Predicate => self.condition(v),
            Kind::Modifier => self.modifier(v),
            Kind::Table => self.table(v),
            Kind::Int | Kind::Float => self.number(v, kind),
            Kind::Advancement => self.advancement(v),
            Kind::Slots => match kind_of(v) {
                "group" => self.set(&v["terms"], kind),
                "filtered" | "limit_slots" | "contents" => self.field(v, "slot_source", kind),
                _ => Ok(()),
            },
        }
    }

    fn condition(&mut self, v: &Value) -> Check {
        let k = kind_of(v).to_owned();
        Self::need(
            v,
            match &*k {
                "all_of" | "any_of" => &["terms"],
                "inverted" => &["term"],
                "random_chance" => &["chance"],
                "int_value_check" | "float_value_check" => &["test"],
                "time_check" => &["value", "clock"],
                "entity_scores" => &["entity", "scores"],
                "entity_properties" => &["entity"],
                "table_bonus" => &["enchantment", "chances"],
                "random_chance_with_enchanted_bonus" => &["enchantment", "enchanted_chance", "unenchanted_chance"],
                _ => &[],
            },
        )?;
        match &*k {
            "all_of" | "any_of" => self.set(&v["terms"], Kind::Predicate),
            "inverted" => self.field(v, "term", Kind::Predicate),
            "random_chance" => self.field(v, "chance", Kind::Float),
            "int_value_check" | "float_value_check" => {
                let n = if k == "int_value_check" { Kind::Int } else { Kind::Float };
                self.field(v, "value", n)?;
                self.range(&v["test"], n)
            }
            "time_check" => self.range(&v["value"], Kind::Int),
            "entity_scores" => v["scores"].as_object().into_iter().flatten().try_for_each(|(_, r)| self.range(r, Kind::Int)),
            _ => Ok(()),
        }
    }

    fn modifier(&mut self, v: &Value) -> Check {
        let k = kind_of(v).to_owned();
        Self::need(
            v,
            match &*k {
                "sequence" => &["functions"],
                "set_count" => &["count"],
                "set_item" => &["item"],
                "set_components" => &["components"],
                "set_damage" => &["damage"],
                "set_attributes" => &["modifiers"],
                "set_custom_data" => &["tag"],
                "enchant_with_levels" => &["levels"],
                "enchanted_count_increase" => &["enchantment", "count"],
                "limit_count" => &["limit"],
                "filtered" => &["item_filter"],
                "modify_contents" => &["component", "modifier"],
                "set_contents" => &["component", "entries"],
                "set_loot_table" => &["loot_table_id"],
                "set_ominous_bottle_amplifier" => &["amplifier"],
                "set_random_dyes" => &["number_of_dyes"],
                _ => &[],
            },
        )?;
        self.field(v, "condition", Kind::Predicate)?;
        let mut each = |list: &str, key: &str, kind| v[list].as_array().into_iter().flatten().try_for_each(|x| self.field(x, key, kind));
        match &*k {
            "set_attributes" => each("modifiers", "amount", Kind::Float),
            "set_stew_effect" => each("effects", "duration", Kind::Int),
            "sequence" => self.set(&v["functions"], Kind::Modifier),
            "filtered" => {
                self.field(v, "on_pass", Kind::Modifier)?;
                self.field(v, "on_fail", Kind::Modifier)
            }
            "modify_contents" => self.field(v, "modifier", Kind::Modifier),
            "set_contents" => self.entries(&v["entries"]),
            "set_loot_table" => v["loot_table_id"].as_str().map_or(Ok(()), |t| self.refer(t, Kind::Table)),
            "set_count" => self.field(v, "count", Kind::Int),
            "enchant_with_levels" => self.field(v, "levels", Kind::Int),
            "set_ominous_bottle_amplifier" => self.field(v, "amplifier", Kind::Int),
            "set_random_dyes" => self.field(v, "number_of_dyes", Kind::Int),
            "enchanted_count_increase" => self.field(v, "count", Kind::Float),
            "set_damage" => self.field(v, "damage", Kind::Float),
            "limit_count" => self.range(&v["limit"], Kind::Int),
            "set_enchantments" => v["enchantments"].as_object().into_iter().flatten().try_for_each(|(_, n)| self.holder(n, Kind::Int)),
            "set_custom_model_data" => {
                for (key, kind) in [("floats", Kind::Float), ("colors", Kind::Int)] {
                    v[key]["values"].as_array().into_iter().flatten().try_for_each(|n| self.holder(n, kind))?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn table(&mut self, v: &Value) -> Check {
        if v.get("pools").is_some_and(|p| !p.is_array()) {
            return Err("its pools aren't a list".into());
        }
        self.field(v, "modifier", Kind::Modifier)?;
        for pool in v["pools"].as_array().into_iter().flatten() {
            Self::need(pool, &["rolls"])?;
            self.field(pool, "condition", Kind::Predicate)?;
            self.field(pool, "modifier", Kind::Modifier)?;
            self.field(pool, "rolls", Kind::Int)?;
            self.field(pool, "bonus_rolls", Kind::Float)?;
            self.entries(&pool["entries"])?;
        }
        Ok(())
    }

    fn entries(&mut self, v: &Value) -> Check {
        for e in v.as_array().ok_or("its entries aren't a list")? {
            self.known(e, "type", "loot_pool_entry_type")?;
            match kind_of(e) {
                "item" => self.item(e["name"].as_str().ok_or("an item has no name")?)?,
                "dynamic" => Self::need(e, &["name"])?,
                "tag" => Self::need(e, &["items"])?,
                "slots" => {
                    Self::need(e, &["slot_source"])?;
                    self.field(e, "slot_source", Kind::Slots)?;
                }
                "loot_table" => {
                    Self::need(e, &["value"])?;
                    self.set(&e["value"], Kind::Table)?;
                }
                "alternatives" | "sequence" | "group" => self.entries(&e["children"])?,
                _ => {}
            }
            self.field(e, "condition", Kind::Predicate)?;
            self.field(e, "modifier", Kind::Modifier)?;
        }
        Ok(())
    }

    fn number(&mut self, v: &Value, kind: Kind) -> Check {
        let k = kind_of(v).to_owned();
        let fields: &[&str] = match &*k {
            "uniform" => &["min", "max"],
            "constant" => &["value"],
            "binomial" => &["n", "p"],
            "add" | "mul" | "avg" | "max" | "min" | "length" => &["inputs"],
            "sub" | "div" | "mod" | "floor_div" | "floor_mod" => &["left", "right"],
            "pow" => &["base", "exponent"],
            "abs" | "negate" | "from_float" | "from_int" | "floor" | "ceil" | "round" | "sqrt" | "sin" | "cos" | "truncate" => &["input"],
            "conditional" => &["on_true", "condition"],
            "number_dispatcher" => &["cases"],
            "weighted_list" => &["distribution"],
            "enchantment_level" => &["amount"],
            "score" => &["score", "target"],
            _ => &[],
        };
        Self::need(v, fields)?;
        match &*k {
            "conditional" => {
                self.field(v, "condition", Kind::Predicate)?;
                self.field(v, "on_true", kind)?;
                self.field(v, "on_false", kind)
            }
            "number_dispatcher" => {
                for case in v["cases"].as_array().into_iter().flatten() {
                    self.field(case, "condition", Kind::Predicate)?;
                    self.field(case, "value", kind)?;
                }
                self.field(v, "default", kind)
            }
            "add" | "mul" | "avg" | "max" | "min" | "length" => self.set(&v["inputs"], kind),
            "from_int" => self.field(v, "input", Kind::Int),
            "from_float" => self.field(v, "input", Kind::Float),
            "binomial" => {
                self.field(v, "n", Kind::Int)?;
                self.field(v, "p", Kind::Float)
            }
            "weighted_list" => v["distribution"].as_array().into_iter().flatten().try_for_each(|e| self.field(e, "data", kind)),
            "storage" | "score" => self.field(v, "fallback", kind),
            "constant" | "enchantment_level" | "environment_attribute" => Ok(()),
            _ => fields.iter().try_for_each(|f| self.field(v, f, kind)),
        }
    }

    fn advancement(&mut self, v: &Value) -> Check {
        let criteria = v["criteria"].as_object().filter(|c| !c.is_empty()).ok_or("it has no criteria")?;
        if let Some(groups) = v.get("requirements") {
            let names: Option<Vec<&str>> = groups
                .as_array()
                .and_then(|g| g.iter().map(Value::as_array).collect::<Option<Vec<_>>>())
                .and_then(|g| g.into_iter().flatten().map(Value::as_str).collect());
            let names: BTreeSet<&str> = names.ok_or("its requirements are malformed")?.into_iter().collect();
            if names != criteria.keys().map(String::as_str).collect() {
                return Err("its requirements don't match its criteria".into());
            }
        }
        for c in criteria.values() {
            self.known(c, "trigger", "trigger_type")?;
            let (conditions, trigger) = (&c["conditions"], c["trigger"].as_str().unwrap_or("").trim_start_matches("minecraft:"));
            if trigger == "impossible" {
                continue;
            }
            // Every place a trigger takes a predicate, by trigger.
            let fields: &[&str] = match trigger {
                "bred_animals" => &["parent", "partner", "child"],
                "cured_zombie_villager" => &["zombie", "villager"],
                "effects_changed" => &["source"],
                "fall_after_explosion" => &["cause"],
                "lightning_strike" => &["lightning", "bystander"],
                "target_hit" => &["projectile"],
                "villager_trade" => &["villager"],
                "fishing_rod_hooked"
                | "player_killed_entity"
                | "entity_killed_player"
                | "kill_mob_near_sculk_catalyst"
                | "thrown_item_picked_up_by_entity"
                | "thrown_item_picked_up_by_player"
                | "player_hurt_entity"
                | "player_interacted_with_entity"
                | "player_sheared_equipment"
                | "summoned_entity"
                | "tame_animal" => &["entity"],
                "any_block_use" | "default_block_use" | "item_used_on_block" | "placed_block" | "allay_drop_item_on_block" => &["location"],
                _ => &[],
            };
            self.field(conditions, "player", Kind::Predicate)?;
            fields.iter().try_for_each(|f| self.field(conditions, f, Kind::Predicate))?;
            if matches!(trigger, "channeled_lightning" | "killed_by_arrow") {
                conditions["victims"].as_array().into_iter().flatten().try_for_each(|x| self.holder(x, Kind::Predicate))?;
            }
        }
        Ok(())
    }

    /// A tag of the graph: every entry it requires has to be there.
    fn tag(&mut self, v: &Value, kind: Kind) -> Check {
        for e in v["values"].as_array().ok_or("it has no values")? {
            let (name, required) = match e {
                Value::String(s) => (s.as_str(), true),
                _ => (e["id"].as_str().ok_or("an entry has no id")?, e["required"].as_bool().unwrap_or(true)),
            };
            if required {
                self.refer(name, kind)?;
            }
        }
        Ok(())
    }

    fn ingredient(&self, v: &Value) -> Check {
        match v {
            Value::String(s) => match s.strip_prefix('#') {
                Some(tag) => full(tag).map(drop).ok_or_else(|| format!("{s} isn't an id")),
                None => self.item(s),
            },
            Value::Array(all) if !all.is_empty() => {
                all.iter().try_for_each(|x| x.as_str().map_or_else(|| Err("an ingredient is malformed".into()), |_| self.ingredient(x)))
            }
            // Horizon reads some of NeoForge's ingredient objects; a Fabric mod's own kinds need its code.
            _ => Err("an ingredient is of a kind Horizon doesn't have".into()),
        }
    }

    fn recipe(&self, v: &Value) -> Check {
        let name = v["type"].as_str().ok_or("it has no type")?;
        let id = full(name).ok_or_else(|| format!("{name} isn't an id"))?;
        // A mod's own kind of recipe is never read, so it does no harm; nor does it do anything.
        let Some(kind) = id.strip_prefix("minecraft:") else { return Ok(()) };
        let keys: &[&str] = match kind {
            "crafting_shapeless" | "crafting_shaped" | "crafting_special_repairitem" => &[],
            "crafting_special_bannerduplicate" => &["banner"],
            "crafting_special_shielddecoration" => &["banner", "target"],
            "crafting_transmute" => &["input", "material"],
            "crafting_dye" | "crafting_special_firework_star_fade" => &["target", "dye"],
            "crafting_imbue" | "crafting_special_bookcloning" => &["source", "material"],
            "crafting_special_firework_rocket" => &["shell", "fuel", "star"],
            "crafting_special_firework_star" => &["dye", "fuel", "trail", "twinkle"],
            "crafting_special_mapextending" => &["map", "material"],
            "crafting_decorated_pot" => &["back", "left", "right", "front"],
            "brewing" => &["input", "reagent"],
            "smithing_transform" | "smithing_trim" => &["base", "template", "addition"],
            "smelting" | "blasting" | "smoking" | "campfire_cooking" | "stonecutting" => &["ingredient"],
            _ => return Err(format!("nothing registers the recipe type {id}")),
        };
        for key in keys {
            match v.get(*key) {
                Some(x) if kind == "brewing" => self.ingredient(&x["item"])?,
                Some(x) => self.ingredient(x)?,
                None if kind == "smithing_transform" && *key != "base" => {}
                None => return Err(format!("it has no {key}")),
            }
        }
        match kind {
            "crafting_shapeless" => {
                let all = v["ingredients"].as_array().filter(|a| (1..=9).contains(&a.len())).ok_or("it needs 1 to 9 ingredients")?;
                all.iter().try_for_each(|x| self.ingredient(x))?;
            }
            "crafting_shaped" => {
                let keys = v["key"].as_object().ok_or("it has no key")?;
                let rows: Option<Vec<&str>> = v["pattern"].as_array().and_then(|p| p.iter().map(Value::as_str).collect());
                let rows = rows.filter(|r| (1..=3).contains(&r.len())).ok_or("its pattern is malformed")?;
                let width = rows[0].chars().count();
                if !(1..=3).contains(&width) || rows.iter().any(|r| r.chars().count() != width) {
                    return Err("its pattern is malformed".into());
                }
                let used: BTreeSet<String> = rows.iter().flat_map(|r| r.chars()).filter(|c| *c != ' ').map(String::from).collect();
                if used.is_empty() || used != keys.keys().cloned().collect() {
                    return Err("its pattern doesn't match its key".into());
                }
                keys.values().try_for_each(|x| self.ingredient(x))?;
            }
            "crafting_special_firework_star" => {
                v["shapes"].as_object().into_iter().flatten().try_for_each(|(_, x)| self.ingredient(x))?;
            }
            _ => {}
        }
        if matches!(kind, "smithing_trim" | "crafting_special_repairitem") {
            return Ok(());
        }
        let result = &v[if kind == "brewing" { "output" } else { "result" }];
        match result.as_str().or_else(|| result["id"].as_str()) {
            Some(id) => self.item(id)?,
            None if matches!(kind, "crafting_transmute" | "crafting_special_mapextending") && result.is_object() => {}
            None => return Err("it has no result".into()),
        }
        if result.get("count").is_some_and(|c| c.as_u64().is_none_or(|n| !(1..=99).contains(&n))) {
            return Err("its count isn't 1 to 99".into());
        }
        let parts = result["components"].as_object().into_iter().flat_map(|c| c.keys());
        for c in parts {
            let id = full(c.trim_start_matches('!')).unwrap_or_default();
            if !self.vanilla.has("data_component_type", &id) {
                return Err(format!("nothing registers the component {c}"));
            }
        }
        Ok(())
    }
}

/// Whether a file under `data/<ns>/` is in one of the game's registries that a world loads whole and that isn't checked
/// file by file here. A folder the game doesn't know is some mod's own: nothing reads it, so it does no harm.
fn world_wide(rest: &str, vanilla: &Vanilla) -> bool {
    let folder = rest.split('/').next().unwrap_or("");
    let checked = matches!(folder, "recipe" | "function" | "structure" | "tags" | "tag") || GRAPH.contains(&folder);
    let theirs = |r: &String| r == folder || r.strip_prefix(folder).is_some_and(|r| r.starts_with('/'));
    !checked && (matches!(folder, "dimension" | "dimension_type") || vanilla.0.keys().any(theirs))
}

/// Every string in it that reads as an id with a namespace.
fn ids<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    let mut add = |s: &'a str| {
        let bare = s.trim_start_matches('#');
        if bare.contains(':') && full(bare).is_some() {
            out.push(s);
        }
    };
    match v {
        Value::String(s) => add(s),
        Value::Array(a) => a.iter().for_each(|x| ids(x, out)),
        Value::Object(o) => {
            for (k, x) in o {
                if k.contains(':') && full(k).is_some() {
                    out.push(k);
                }
                ids(x, out);
            }
        }
        _ => {}
    }
}

/// World generation, enchantments and other registries the world loads whole. Their formats aren't checked one by one
/// here, but every id in them has to exist. One that doesn't takes them all out, since they build on each other.
fn world_registries(files: &mut Files, vanilla: &Vanilla, items: &HashSet<String>, dropped: &mut Vec<(String, String)>) {
    let names: Vec<String> =
        files.keys().filter(|n| split(n).is_some_and(|(_, r)| world_wide(r, vanilla) && r.ends_with(".json"))).cloned().collect();
    let mut own: HashSet<String> = items.clone();
    for n in files.keys() {
        let Some((ns, rest)) = split(n) else { continue };
        let stem = rest.rsplit_once('.').map_or(rest, |r| r.0);
        // `worldgen/feature/a/b` is `a/b` in one registry and `feature/a/b` in none, but a wrong hit costs little.
        let mut path = stem;
        while let Some((_, below)) = path.split_once('/') {
            own.insert(format!("{ns}:{below}"));
            path = below;
        }
    }
    let why = names.iter().find_map(|n| {
        let Ok(v) = serde_json::from_slice::<Value>(&files[n]) else { return Some(format!("{n} can't be read")) };
        let mut found = Vec::new();
        ids(&v, &mut found);
        let missing = found.into_iter().find(|id| {
            let id = full(id.trim_start_matches('#')).unwrap_or_default();
            !own.contains(&id) && !vanilla.anywhere(&id)
        })?;
        Some(format!("{n} needs {missing}, which isn't there"))
    });
    if let Some(why) = why {
        for n in names {
            files.remove(&n);
            dropped.push((n, format!("world data is loaded as a whole, and {why}")));
        }
    }
}

/// Leaves out what would stop a world from opening.
pub fn settle(files: &mut Files) -> Settled {
    let vanilla = Vanilla::load();
    let mut out = Settled::default();
    let mut items = HashSet::new();
    for (n, b) in files.iter() {
        let Some((ns, rest)) = split(n) else { continue };
        let block = rest.strip_prefix("horizon/block/");
        if let Some(path) = block.or_else(|| rest.strip_prefix("horizon/item/")).and_then(|p| p.strip_suffix(".json")) {
            // A block has an item unless it says no.
            let none = block.is_some() && serde_json::from_slice::<Value>(b).is_ok_and(|v| v["item"] == Value::Bool(false));
            if !none {
                items.insert(format!("{ns}:{path}"));
            }
        }
    }
    world_registries(files, &vanilla, &items, &mut out.dropped);
    loop {
        let own: HashSet<_> = files.keys().filter_map(|n| element(n)).map(|(k, id, tag)| (k.folder(), id, tag)).collect();
        let mut check = Checker { vanilla: &vanilla, items: &items, own: &own, uses: vec![] };
        let (mut bad, mut uses) = (Vec::new(), HashMap::new());
        for (n, b) in files.iter() {
            let graph = element(n);
            let recipe = split(n).is_some_and(|(_, r)| r.starts_with("recipe/") && r.ends_with(".json"));
            if graph.is_none() && !recipe {
                continue;
            }
            check.uses.clear();
            let read = serde_json::from_slice::<Value>(b).map_err(|_| "it isn't valid JSON".to_owned());
            let result = read.and_then(|v| match &graph {
                Some((kind, _, true)) => check.tag(&v, *kind),
                Some((kind, _, false)) => check.value(&v, *kind),
                None => check.recipe(&v),
            });
            match result {
                Err(why) => bad.push((n.clone(), why)),
                Ok(()) => drop(uses.insert(n.clone(), std::mem::take(&mut check.uses))),
            }
        }
        if bad.is_empty() {
            bad = circles(&uses);
        }
        if bad.is_empty() {
            break;
        }
        for (n, _) in &bad {
            files.remove(n);
        }
        out.dropped.extend(bad);
    }
    // A block that drops nothing loses the player's items; dropping itself is what most of them do.
    for (n, _) in &out.dropped {
        let Some((Kind::Table, id, false)) = element(n) else { continue };
        let Some(block) = id.split_once(":blocks/").map(|(ns, path)| format!("{ns}:{path}")) else { continue };
        if items.contains(&block) {
            let table = serde_json::json!({"type": "minecraft:block", "pools": [{
                "rolls": 1,
                "entries": [{"type": "minecraft:item", "name": block}],
                "condition": {"type": "minecraft:survives_explosion"}
            }]});
            files.insert(n.clone(), table.to_string().into_bytes());
            out.plain_drops += 1;
        }
    }
    out
}

/// Files that lead back to themselves, which Horizon refuses too.
fn circles(uses: &HashMap<String, Vec<(&'static str, String, bool)>>) -> Vec<(String, String)> {
    let name = |(folder, id, tag): &(&str, String, bool)| {
        let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
        format!("data/{ns}/{}{folder}/{path}.json", if *tag { "tags/" } else { "" })
    };
    let returns = |start: &String| {
        let (mut seen, mut todo) = (HashSet::new(), vec![start.clone()]);
        while let Some(n) = todo.pop() {
            for next in uses.get(&n).into_iter().flatten().map(name) {
                if next == *start {
                    return true;
                }
                if seen.insert(next.clone()) {
                    todo.push(next);
                }
            }
        }
        false
    };
    let mut all: Vec<_> = uses.keys().filter(|n| returns(n)).map(|n| (n.clone(), "it leads back to itself".to_owned())).collect();
    all.sort();
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn files(list: &[(&str, Value)]) -> Files {
        list.iter().map(|(n, v)| ((*n).to_owned(), v.to_string().into_bytes())).collect()
    }

    fn names(s: &Settled) -> Vec<&str> {
        s.dropped.iter().map(|d| d.0.as_str()).collect()
    }

    /// NukeCraft 1.1.4, 2026-12-22: triggers its Java registers kept worlds from opening.
    #[test]
    fn advancements_with_a_mods_own_trigger_are_left_out() {
        let one = |t: &str| json!({"criteria": {"a": {"trigger": t}}, "requirements": [["a"]]});
        let mut f = files(&[
            ("data/nuke/advancement/root.json", one("minecraft:inventory_changed")),
            ("data/nuke/advancement/detonate.json", one("nuke:detonated_nuke")),
        ]);
        assert_eq!(names(&settle(&mut f)), ["data/nuke/advancement/detonate.json"]);
        assert!(f.contains_key("data/nuke/advancement/root.json"));
    }

    #[test]
    fn what_needs_a_dropped_file_goes_too() {
        let table = |e: Value| json!({"pools": [{"rolls": 1, "entries": [e]}]});
        let mut f = files(&[
            ("data/a/loot_table/one.json", table(json!({"type": "loot_table", "value": "a:two"}))),
            ("data/a/loot_table/two.json", table(json!({"type": "item", "name": "a:missing"}))),
            ("data/a/loot_table/loop.json", table(json!({"type": "loot_table", "value": "a:loop"}))),
            ("data/a/loot_table/good.json", table(json!({"type": "minecraft:item", "name": "minecraft:stick"}))),
            ("data/a/tags/loot_table/all.json", json!({"values": ["a:one", {"id": "a:never", "required": false}]})),
        ]);
        settle(&mut f);
        assert_eq!(f.keys().collect::<Vec<_>>(), ["data/a/loot_table/good.json"]);
    }

    #[test]
    fn a_block_without_its_table_drops_itself() {
        let odd = json!({"pools": [{"rolls": 1, "entries": [{"type": "minecraft:item", "name": "a:slab",
            "condition": {"type": "minecraft:block_state_property"}}]}]});
        let mut f = files(&[
            ("data/a/horizon/block/slab.json", json!({"template": "minecraft:stone"})),
            ("data/a/loot_table/blocks/slab.json", odd),
        ]);
        assert_eq!(settle(&mut f).plain_drops, 1);
        assert!(String::from_utf8_lossy(&f["data/a/loot_table/blocks/slab.json"]).contains("survives_explosion"));
        assert_eq!(settle(&mut f), Settled::default());
    }

    #[test]
    fn recipes_need_their_items_and_a_known_type() {
        let shapeless = |i: &str, r: &str| json!({"type": "minecraft:crafting_shapeless", "ingredients": [i], "result": {"id": r}});
        let mut f = files(&[
            ("data/a/horizon/item/gem.json", json!({"template": "minecraft:stick"})),
            ("data/a/recipe/good.json", shapeless("#minecraft:planks", "a:gem")),
            ("data/a/recipe/no_item.json", shapeless("a:gone", "a:gem")),
            ("data/a/recipe/no_type.json", json!({"type": "minecraft:crafting_special_armordye"})),
            ("data/a/recipe/own_type.json", json!({"type": "a:infusion"})),
        ]);
        assert_eq!(names(&settle(&mut f)), ["data/a/recipe/no_item.json", "data/a/recipe/no_type.json"]);
    }

    #[test]
    fn world_data_stays_whole_or_goes() {
        let ore = |t: &str| json!({"type": t, "size": 4, "state": {"Name": "minecraft:stone"}});
        let mut f = files(&[("data/a/worldgen/feature/ore.json", ore("minecraft:ore"))]);
        f.extend(files(&[("data/a/config_of_mine/x.json", json!({"attribute": "minecraft:generic.max_health"}))]));
        assert_eq!(settle(&mut f), Settled::default());
        f.extend(files(&[("data/a/worldgen/feature/odd.json", ore("a:spiral"))]));
        assert_eq!(settle(&mut f).dropped.len(), 2);
        assert_eq!(f.len(), 1);
    }
}
