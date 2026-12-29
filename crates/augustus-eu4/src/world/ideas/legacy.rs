// SPDX-License-Identifier: GPL-3.0-only

//! Only for restoring implicit selections through save v25. The previous loader
//! folded files by virtual path, ignored scripted triggers and had no faith groups.
//! Keep its inputs from the bookmark, never from the saved country's current state.

use super::*;
use std::sync::OnceLock;

type Declaration = (String, Option<Vec<Field>>);

#[derive(Debug, Default)]
pub(super) struct Declarations {
    files: BTreeMap<PathBuf, Vec<Declaration>>,
    ordered: OnceLock<Vec<(String, Vec<Field>)>>,
}

impl Declarations {
    pub(super) fn record(&mut self, path: &Path, id: &str, triggers: Option<&[Field]>) {
        self.files.entry(path.into()).or_default().push((
            id.into(),
            triggers.map(|t| t.first().map_or_else(Vec::new, |f| f.fields.clone())),
        ));
    }

    fn ordered(&self) -> &[(String, Vec<Field>)] {
        self.ordered.get_or_init(|| {
            let mut seen = BTreeMap::new();
            let mut order = Vec::new();
            for (id, trigger) in self.files.values().flatten() {
                if seen.insert(id, trigger).is_none() {
                    order.push(id);
                }
            }
            order
                .into_iter()
                .filter_map(|id| Some((id.clone(), seen[id].clone()?)))
                .collect()
        })
    }
}

#[derive(Debug, Default)]
pub(super) struct Opening {
    declarations: Arc<Declarations>,
    countries: BTreeMap<String, Bookmark>,
}

#[derive(Debug)]
struct Bookmark {
    culture: Option<String>,
    culture_group: Option<String>,
    religion: Option<String>,
    dynasty: Option<String>,
    government: Option<String>,
    reforms: Vec<String>,
    technology_group: Option<String>,
    flags: BTreeSet<String>,
}

impl Opening {
    pub(super) fn new(
        declarations: Arc<Declarations>,
        countries: &BTreeMap<String, Country>,
        history: &CountryHistory,
        cultures: &BTreeMap<String, String>,
    ) -> Self {
        let countries = countries
            .iter()
            .map(|(tag, country)| {
                let info = history.presentations.get(tag);
                let government = country.government.as_ref();
                (
                    tag.clone(),
                    Bookmark {
                        culture: country.primary_culture.clone(),
                        culture_group: country
                            .primary_culture
                            .as_ref()
                            .and_then(|id| cultures.get(id))
                            .cloned(),
                        religion: country.religion.clone(),
                        dynasty: info.and_then(|p| p.dynasty.clone()),
                        government: government
                            .map(|g| g.kind.clone())
                            .or_else(|| info.and_then(|p| p.government.clone())),
                        reforms: government
                            .map(|g| {
                                g.selected_reforms()
                                    .into_iter()
                                    .map(str::to_owned)
                                    .collect()
                            })
                            .unwrap_or_else(|| {
                                info.map(|p| p.government_reforms.clone())
                                    .unwrap_or_default()
                            }),
                        technology_group: history
                            .groups
                            .get(tag)
                            .and_then(|g| g.technology_group.clone()),
                        flags: history.flags.get(tag).cloned().unwrap_or_default(),
                    },
                )
            })
            .collect();
        Self {
            declarations,
            countries,
        }
    }

    pub(super) fn select(&self, tag: &str) -> Option<&str> {
        let facts = self.countries.get(tag)?;
        self.declarations
            .ordered()
            .iter()
            .find(|(_, fields)| facts.group(tag, fields, true) == TriBool::True)
            .map(|(id, _)| id.as_str())
    }
}

impl Bookmark {
    fn group(&self, tag: &str, fields: &[Field], all: bool) -> TriBool {
        let terms = fields.iter().map(|f| self.term(tag, f));
        if all {
            TriBool::all(terms)
        } else {
            !TriBool::all(terms.map(|t| !t))
        }
    }

    fn term(&self, tag: &str, field: &Field) -> TriBool {
        let value = field.value.as_deref();
        match field.key.as_str() {
            "AND" => return self.group(tag, &field.fields, true),
            "OR" => return self.group(tag, &field.fields, false),
            "NOT" => return !self.group(tag, &field.fields, true),
            "tag" => Some(tag) == value,
            "has_country_flag" => value.is_some_and(|v| self.flags.contains(v)),
            "primary_culture" => self.culture.as_deref() == value,
            "culture_group" => self.culture_group.as_deref() == value,
            "religion" => self.religion.as_deref() == value,
            "dynasty" => self.dynasty.as_deref() == value,
            "government" => self.government.as_deref() == value,
            "technology_group" => self.technology_group.as_deref() == value,
            "has_reform" => self.reforms.iter().any(|v| Some(v.as_str()) == value),
            "always" => value == Some("yes"),
            "is_revolutionary"
            | "is_revolution_target"
            | "is_colonial_nation"
            | "is_client_nation"
                if matches!(value, Some("yes" | "no")) =>
            {
                value == Some("no")
            }
            _ => return TriBool::Unknown,
        }
        .into()
    }
}
