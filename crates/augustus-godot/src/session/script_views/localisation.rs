// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::CourtPerson;

#[derive(Clone, Copy)]
enum Target<'a> {
    Country(&'a str),
    Province(u32),
    Person(&'a str, Role, &'a CourtPerson),
    Culture(&'a str),
    Religion(&'a str),
    Dynasty(&'a str),
}

#[derive(Clone, Copy)]
enum Role {
    Monarch,
    Heir,
    Consort,
}

impl<'a> From<&'a ScopeTarget> for Target<'a> {
    fn from(value: &'a ScopeTarget) -> Self {
        match value {
            ScopeTarget::Country(tag) => Self::Country(tag),
            ScopeTarget::Province(id) => Self::Province(*id),
        }
    }
}

impl Scripts<'_> {
    pub(in crate::session) fn estate_name(&self, id: &str) -> String {
        let rules = self.opening.state().estate_rules();
        rules
            .definitions
            .iter()
            .find(|def| def.id == id)
            .and_then(|def| self.estate_label(self.actor, def))
            .or_else(|| self.text(id))
            .unwrap_or(id)
            .to_owned()
    }

    fn estate_label(&self, tag: &str, def: &augustus_core::EstateDef) -> Option<&str> {
        if !def.custom_names.is_empty() {
            let scope = ScopeContext::country(tag);
            let eval = self.eval();
            for (key, condition) in &def.custom_names {
                if eval.eval_bool(&scope, condition)
                    && let Some(name) = self.text(key)
                {
                    return Some(name);
                }
            }
        }
        self.text(&def.id)
    }

    pub(in crate::session) fn actor_text(&self, key: &str) -> String {
        self.script_text(&ScopeContext::country(self.actor), key)
    }

    pub(in crate::session) fn script_text(&self, context: &ScopeContext, key: &str) -> String {
        substitute(self.text(key).unwrap_or(key), |token| {
            self.localisation_value(token, (&context.root).into(), Some(context), self.room)
        })
    }

    pub(in crate::session) fn ui_text_values(
        &self,
        tokens: &PackedStringArray,
        country: &str,
        province: i64,
        room: Option<&network::RoomHandle>,
    ) -> VarDictionary {
        let root = if province == 0 {
            Target::Country(if country.is_empty() {
                self.actor
            } else {
                country
            })
        } else if let Ok(id) = u32::try_from(province) {
            Target::Province(id)
        } else {
            return VarDictionary::new();
        };
        let mut out = VarDictionary::new();
        for token in tokens.as_slice() {
            if let Some(value) = self.localisation_value(&token.to_string(), root, None, room) {
                let value = crate::error_text::plain(self.opening, &value);
                if !value.is_empty() {
                    out.set(token, value.as_str());
                }
            }
        }
        out
    }

    fn localisation_value(
        &self,
        expression: &str,
        root: Target<'_>,
        context: Option<&ScopeContext>,
        room: Option<&network::RoomHandle>,
    ) -> Option<String> {
        use Target::*;

        if expression == "GetYear" {
            return Some(self.date.year().to_string());
        }
        let mut segments = expression.split('.');
        let field = segments.next_back()?;
        let head = segments.next()?;
        let mut target =
            if head.eq_ignore_ascii_case("Root") || head.eq_ignore_ascii_case("Country") {
                root
            } else if head.eq_ignore_ascii_case("This") {
                context.map_or(root, |c| (&c.current).into())
            } else if head.eq_ignore_ascii_case("From") {
                context.map_or(Country(self.actor), |c| (&c.from).into())
            } else if head.eq_ignore_ascii_case("Prev") {
                context?.prev.as_ref()?.into()
            } else if let Some(key) = head.strip_prefix("event_target:") {
                context?.event_targets.get(key)?.into()
            } else if !head.is_empty() && head.bytes().all(|b| b.is_ascii_digit()) {
                Province(head.parse().ok()?)
            } else if head.len() == 3
                && head
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            {
                Country(head)
            } else {
                return None;
            };
        let variable = if field == "GetValue" {
            Some(segments.next_back().filter(|key| !key.is_empty())?)
        } else {
            None
        };

        let world = self.opening.state();
        let observer = room.is_some_and(|r| r.observer);
        let explored = |id: u32| {
            world
                .player_visibility()
                .get(id as usize)
                .is_some_and(|&v| v > 0)
        };
        let visible = |target: Target<'_>| match target {
            Country(tag) => {
                room.is_none()
                    || observer
                    || tag == self.actor
                    || world.owned_land_provinces(tag).any(explored)
            }
            Province(id) => id != 0 && (room.is_none() || explored(id)),
            _ => true,
        };
        let local = |id: &str| {
            self.text(id)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        };

        for segment in segments {
            // Check each parent before leaving it, so even a public name cannot disclose a hidden relation.
            if !visible(target) {
                return None;
            }
            target = match (target, segment) {
                (Country(tag), "Country") => Country(tag),
                (Country(tag), "Capital") => Province(world.country(tag)?.capital?),
                (Country(tag), "ColonialParent") => Country(
                    world
                        .country(tag)?
                        .dynamic_meta
                        .as_ref()?
                        .parent_tag
                        .as_str(),
                ),
                (Country(tag), "Overlord") => {
                    Country(world.diplomacy().subject(tag)?.overlord.as_str())
                }
                (Country(tag), "Monarch") => {
                    Person(tag, Role::Monarch, world.country(tag)?.monarch.as_ref()?)
                }
                (Country(tag), "Heir") => {
                    Person(tag, Role::Heir, world.country(tag)?.heir.as_ref()?)
                }
                (Country(tag), "Consort") => {
                    Person(tag, Role::Consort, world.country(tag)?.consort.as_ref()?)
                }
                (Country(tag), "Culture") => {
                    Culture(world.country(tag)?.primary_culture.as_deref()?)
                }
                (Country(tag), "Religion") => Religion(world.country(tag)?.religion.as_deref()?),
                (Province(id), "Owner" | "GetOwner" | "Country") => {
                    Country(world.province(id)?.owner.as_deref()?)
                }
                (Province(id), "Controller" | "GetController") => {
                    Country(world.province(id)?.controller.as_deref()?)
                }
                (Province(id), "Culture") => Culture(world.province(id)?.culture.as_deref()?),
                (Province(id), "Religion") => Religion(world.province(id)?.religion.as_deref()?),
                (Person(_, _, person), "Dynasty") => Dynasty(person.dynasty.as_deref()?),
                _ => return None,
            };
        }
        if !visible(target) {
            return None;
        }
        match target {
            Country(tag) => {
                let country = world.country(tag)?;
                let private = room.is_none_or(|r| {
                    !r.observer && r.controlled_country.as_deref() == Some(tag) && tag == self.actor
                });
                match field {
                    "GetName" | "GetUsableName" => {
                        let value = self.country_name(tag);
                        (value != tag).then_some(value)
                    }
                    "GetAdjective" => crate::tooltip::english(self.opening, &format!("{tag}_ADJ"))
                        .filter(|value| !value.is_empty())
                        .map(str::to_owned),
                    "GetTag" => Some(tag.to_owned()),
                    "GovernmentName" => local(self.opening.government_name_key(tag, self.date)?),
                    "GetStability" => Some(country.stability.to_string()),
                    "GetPrestige" => Some(milli(country.prestige_milli.into())),
                    "GetTreasury" if private => {
                        Some(country.finances.treasury().normalize().to_string())
                    }
                    "GetDevelopment" if room.is_none() || observer || tag == self.actor => {
                        let total = world
                            .owned_land_provinces(tag)
                            .filter(|&id| room.is_none() || explored(id))
                            .try_fold(0, |total, id| {
                                Some(total + world.province(id)?.development.total()?)
                            })?;
                        Some(total.to_string())
                    }
                    "GetValue" if private => Some(milli(
                        world
                            .script_state()
                            .variable(&ScopeTarget::Country(tag.to_owned()), variable?),
                    )),
                    _ if private => {
                        // Get…Name 使用阶层的基础名称，返回这个国家实际生效的称呼。
                        let base = field.strip_prefix("Get")?.strip_suffix("Name")?;
                        let def = world.estate_rules().definitions.iter().find(|def| {
                            self.text(&def.id).is_some_and(|name| {
                                name.chars().filter(|c| !c.is_whitespace()).eq(base.chars())
                            })
                        })?;
                        self.estate_label(tag, def).map(str::to_owned)
                    }
                    _ => None,
                }
            }
            Province(id) => {
                let province = world.province(id)?;
                match field {
                    "GetName" => Some(self.opening.province_name(id)),
                    "GetAreaName" => local(self.opening.province_area_key(id)?),
                    "GetCapitalName" => Some(
                        province
                            .city_name
                            .clone()
                            .filter(|name| !name.is_empty())
                            .unwrap_or_else(|| self.opening.province_name(id)),
                    ),
                    "GetTradeGoodsName" => local(province.trade_good.as_deref()?),
                    "GetDevelopment" => Some(province.development.total()?.to_string()),
                    "GetValue" if room.is_none() => Some(milli(
                        world
                            .script_state()
                            .variable(&ScopeTarget::Province(id), variable?),
                    )),
                    _ => None,
                }
            }
            Person(tag, role, person) => match field {
                "GetName" => Some(person.name.clone()),
                "GetTitle" => {
                    use augustus_eu4::world::CourtTitle;
                    let title = match role {
                        Role::Monarch => CourtTitle::Ruler,
                        Role::Heir => CourtTitle::Heir,
                        Role::Consort => CourtTitle::Consort,
                    };
                    local(self.opening.court_title_key(tag, self.date, title)?)
                }
                "GetAdm" => Some(person.adm.to_string()),
                "GetDip" => Some(person.dip.to_string()),
                "GetMil" => Some(person.mil.to_string()),
                "GetAge" => Some(person.age_at(self.date)?.to_string()),
                _ => pronoun(field, person.female).map(str::to_owned),
            },
            Culture(id) => match field {
                "GetName" => local(id),
                "GetGroupName" => local(world.culture_group_of(id)?),
                _ => None,
            },
            Religion(id) if field == "GetName" => local(id),
            Dynasty(id) if field == "GetName" => local(id).or_else(|| Some(id.to_owned())),
            _ => None,
        }
    }
}

fn milli(value: i64) -> String {
    Money::new(value, 3).normalize().to_string()
}

fn pronoun(field: &str, female: bool) -> Option<&'static str> {
    let (male, female_word) = match field {
        "GetHerHim" => ("him", "her"),
        "GetHerHimCap" => ("Him", "Her"),
        "GetHerHis" => ("his", "her"),
        "GetHerHisCap" => ("His", "Her"),
        "GetHerselfHimself" => ("himself", "herself"),
        "GetHerselfHimselfCap" => ("Himself", "Herself"),
        "GetSheHe" => ("he", "she"),
        "GetSheHeCap" => ("He", "She"),
        "GetWomanMan" => ("man", "woman"),
        _ => return None,
    };
    Some(if female { female_word } else { male })
}

fn substitute(source: &str, mut lookup: impl FnMut(&str) -> Option<String>) -> String {
    let mut rendered = String::with_capacity(source.len());
    for part in source.split_inclusive(']') {
        if let Some((before, token)) = part.strip_suffix(']').and_then(|p| p.rsplit_once('['))
            && let Some(value) = lookup(token)
        {
            rendered.push_str(before);
            rendered.push_str(&value);
        } else {
            rendered.push_str(part);
        }
    }
    rendered
}

#[cfg(test)]
#[path = "../../../tests/unit/session/script_views/localisation.rs"]
mod tests;
