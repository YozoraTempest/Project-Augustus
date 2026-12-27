// SPDX-License-Identifier: GPL-3.0-only

use super::{
    ContentFile, Date, Error, Eu4Tape, GameDate, HistoricalCourtPerson, PathBuf, Utf8OrWindows1252,
    ValueReader, apply_court_person, history_day_to_game_date, script, text_value, whole,
};
use jomini::TextTape;

/// 国家历史中一项有效的指挥任命。来源用内容栈的相对路径，宫廷任命另保留身份和开局周岁。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::world) struct Record {
    pub path: PathBuf,
    pub since: Option<GameDate>,
    pub until: Option<GameDate>,
    pub name: String,
    pub kind: String,
    pub fire: u8,
    pub shock: u8,
    pub maneuver: u8,
    pub siege: u8,
    pub personality: Option<String>,
    pub court_role: Option<&'static str>,
    pub age: Option<u16>,
}

impl Record {
    /// 转换当日在役任命；宫廷成员按当前剧本的成年岁数取得指挥权。
    pub(in crate::world) fn into_leader(
        self,
        tag: &str,
        adulthood: Option<u32>,
    ) -> Option<augustus_core::Leader> {
        use augustus_core::{Leader, LeaderHistory, LeaderKind};
        if self
            .age
            .zip(adulthood)
            .is_some_and(|(age, min)| u32::from(age) < min)
        {
            return None;
        }
        let kind = match self.kind.as_str() {
            "general" => LeaderKind::General,
            "conquistador" => LeaderKind::Conquistador,
            "admiral" => LeaderKind::Admiral,
            "explorer" => LeaderKind::Explorer,
            _ => return None,
        };
        Some(Leader {
            is_admiral: kind.is_naval(),
            personality: self.personality.clone(),
            commissioned: self.since,
            country: tag.into(),
            fire: self.fire,
            shock: self.shock,
            maneuver: self.maneuver,
            siege: self.siege,
            history: Some(LeaderHistory {
                name: self.name,
                kind,
                since: self.since,
                until: self.until,
                personality: self.personality,
                court_role: self.court_role.map(str::to_owned),
            }),
        })
    }
}

/// 按日期回放单份国家历史 `file` 的已解析文本 `tape`，返回 `at` 当天仍在任的将领。
/// 任命当天生效，死亡或退役当天失效；同名同类型的在任记录以后一次任命为准。
pub(in crate::world) fn read(
    file: &ContentFile,
    tape: &TextTape<'_>,
    at: Date,
) -> Result<Vec<Record>, Error> {
    if !tape
        .tokens()
        .iter()
        .any(|token| token.as_scalar().is_some_and(|s| s.as_bytes() == b"leader"))
    {
        return Ok(Vec::new());
    }
    let opening = history_day_to_game_date(at)?;
    let mut records = Vec::new();
    let mut ruler = CourtSlot::default();
    let mut heir = CourtSlot::default();
    let dated = script::dated_blocks(file, tape)?;
    for (day, block) in std::iter::once((None, tape.eu4_reader())).chain(
        dated
            .into_iter()
            .take_while(|(date, _)| *date <= at)
            .map(|(date, block)| (Some(date), block)),
    ) {
        for (key, operator, value) in block.fields() {
            let key = key.read_str();
            let slot = match key.as_ref() {
                "leader" => {
                    script::equal(file, operator, &key)?;
                    // 独立任命缺少结束日期时，只能确认任命当天在役。
                    if let Some(record) = appointment(file, &value, day, None)?
                        && record.until.map_or(day == Some(at), |end| opening < end)
                    {
                        records.push(record);
                    }
                    continue;
                }
                "monarch" | "monarch_consort" | "ruler" => &mut ruler,
                "heir" => &mut heir,
                _ => continue,
            };
            script::equal(file, operator, &key)?;
            slot.update(file, &value, day)?;
            if let (Some(r), Some(h)) = (&ruler.owner, &heir.owner)
                && h.is_now_ruler(&r.person)
            {
                heir = CourtSlot::default();
            }
        }
    }
    for (slot, role) in [(ruler, "ruler"), (heir, "heir")] {
        if let (Some(owner), Some(mut record)) = (slot.owner, slot.command)
            && record.until.is_none_or(|end| opening < end)
            && owner.person.birth_date.is_none_or(|birth| birth <= opening)
        {
            record.court_role = Some(role);
            record.age = owner.person.age_at(opening);
            records.push(record);
        }
    }
    records.sort_by_key(|record| record.since);
    let mut unique: Vec<Record> = Vec::new();
    for record in records {
        unique.retain(|old| old.name != record.name || old.kind != record.kind);
        unique.push(record);
    }
    Ok(unique)
}

/// 君主或继承人的任命随本人离任而终止，单独更新能力时保留原任命。
#[derive(Default)]
struct CourtSlot {
    owner: Option<HistoricalCourtPerson>,
    command: Option<Record>,
}

impl CourtSlot {
    fn update(
        &mut self,
        file: &ContentFile,
        value: &ValueReader<'_, '_, Utf8OrWindows1252>,
        day: Option<Date>,
    ) -> Result<(), Error> {
        apply_court_person(file, value, day, &mut self.owner)?;
        let Some(owner) = &self.owner else {
            self.command = None;
            return Ok(());
        };
        let object = value
            .read_object()
            .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
        if object
            .fields()
            .any(|(key, _, _)| key.read_str().eq_ignore_ascii_case("name"))
        {
            self.command = None;
        }
        for (key, operator, child) in object.fields() {
            if key.read_str() == "leader" {
                script::equal(file, operator, "leader")?;
                self.command = appointment(file, &child, day, owner.death_date)?;
            }
        }
        Ok(())
    }
}

fn appointment(
    file: &ContentFile,
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
    day: Option<Date>,
    mut end: Option<Date>,
) -> Result<Option<Record>, Error> {
    let object = value
        .read_object()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
    let (mut name, mut kind, mut personality) = (None, None, None);
    let (mut fire, mut shock, mut maneuver, mut siege) = (None, None, None, None);
    for (key, operator, value) in object.fields() {
        let field = key.read_str();
        script::equal(file, operator, &field)?;
        let text = || text_value(file, &value, &field);
        let pip = || {
            u8::try_from(whole(file, &value, &field)?)
                .map_err(|_| Error::invalid(&file.path, format!("leader {field} out of range")))
        };
        match field.as_ref() {
            "fire" => fire = Some(pip()?),
            "shock" => shock = Some(pip()?),
            "manuever" | "maneuver" => maneuver = Some(pip()?),
            "siege" => siege = Some(pip()?),
            "name" => name = Some(text()?).filter(|s| !s.trim().is_empty()),
            "type" => kind = Some(text()?),
            "personality" => personality = Some(text()?).filter(|s| !s.trim().is_empty()),
            "death_date" | "retire_date" | "retirement_date" => {
                let text = text()?;
                let date = Date::parse(&text)
                    .map_err(|_| Error::invalid(&file.path, format!("invalid {field}: {text}")))?;
                end = Some(end.map_or(date, |prior| prior.min(date)));
            }
            _ => continue,
        }
    }
    let (Some(name), Some(kind), Some(fire), Some(shock), Some(maneuver), Some(siege)) =
        (name, kind, fire, shock, maneuver, siege)
    else {
        return Ok(None);
    };
    if !matches!(
        kind.as_str(),
        "general" | "conquistador" | "admiral" | "explorer"
    ) {
        return Ok(None);
    }
    Ok(Some(Record {
        path: file.virtual_path.clone(),
        since: day.map(history_day_to_game_date).transpose()?,
        until: end.map(history_day_to_game_date).transpose()?,
        name,
        kind,
        fire,
        shock,
        maneuver,
        siege,
        personality,
        court_role: None,
        age: None,
    }))
}

#[cfg(test)]
#[path = "../../../tests/unit/world/history/leaders.rs"]
mod tests;
