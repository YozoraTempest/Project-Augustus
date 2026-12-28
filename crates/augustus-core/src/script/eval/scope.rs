// SPDX-License-Identifier: GPL-3.0-only

use super::{MAX_SCOPE_DEPTH, ScopeContext, ScopeRef, ScopeTarget, World};

/// 条件遍历期间只借用国家标签，省份直接用编号。写入脚本状态时再取得独立值。
#[derive(Clone, Copy)]
pub(super) enum Target<'a> {
    Country(&'a str),
    // Only the borrowed trigger view admits nodes. Effects and persistent
    // event targets cannot accidentally materialize a writable node.
    TradeNode(&'a str),
    Province(u32),
}

impl<'a> From<&'a ScopeTarget> for Target<'a> {
    fn from(value: &'a ScopeTarget) -> Self {
        match value {
            ScopeTarget::Country(t) => Self::Country(t),
            ScopeTarget::Province(p) => Self::Province(*p),
        }
    }
}

impl<'a> Target<'a> {
    pub(super) fn owned(self) -> Option<ScopeTarget> {
        match self {
            Self::Country(t) => Some(ScopeTarget::Country(t.into())),
            Self::TradeNode(_) => None,
            Self::Province(p) => Some(ScopeTarget::Province(p)),
        }
    }

    pub(super) fn country(self) -> Option<&'a str> {
        match self {
            Self::Country(t) => Some(t),
            Self::Province(_) | Self::TradeNode(_) => None,
        }
    }

    pub(super) fn province(self) -> Option<u32> {
        match self {
            Self::Country(_) | Self::TradeNode(_) => None,
            Self::Province(p) => Some(p),
        }
    }

    pub(super) fn node(self, world: &'a World) -> Option<&'a str> {
        match self {
            Self::TradeNode(n) => Some(n),
            Self::Province(id) => world.trade_graph().province_node(id),
            Self::Country(_) => None,
        }
    }

    pub(super) fn geographic_province(self, world: &World) -> Option<u32> {
        match self {
            Self::Province(p) => Some(p),
            Self::Country(t) => world.country(t)?.capital,
            Self::TradeNode(_) => None,
        }
    }

    pub(super) fn owner(self, world: &'a World) -> Option<&'a str> {
        match self {
            Self::Country(t) => Some(t),
            Self::Province(p) => world.province(p)?.owner.as_deref(),
            Self::TradeNode(_) => None,
        }
    }
}

/// 同一次只读条件检查的所有子作用域共用根、来源和事件目标表。
pub(super) struct View<'a> {
    pub(super) origin: &'a ScopeContext,
    pub(super) current: Target<'a>,
    pub(super) from: Target<'a>,
    prev: Option<Target<'a>>,
    depth: u8,
}

impl<'a> View<'a> {
    pub(super) fn new(origin: &'a ScopeContext) -> Self {
        Self {
            origin,
            current: (&origin.current).into(),
            from: (&origin.from).into(),
            prev: origin.prev.as_ref().map(Target::from),
            depth: origin.depth,
        }
    }

    /// 进入下一层时只替换当前对象和 PREV；超过脚本嵌套上限时返回空。
    pub(super) fn enter(&self, current: Target<'a>) -> Option<Self> {
        (self.depth < MAX_SCOPE_DEPTH).then_some(Self {
            origin: self.origin,
            current,
            from: self.from,
            prev: Some(self.current),
            depth: self.depth.saturating_add(1),
        })
    }

    /// 阶层规则可再次调用完整的脚本求值器。仅在已切换作用域时构造对应的上下文。
    pub(super) fn with_context<R>(
        &self,
        read: impl FnOnce(&ScopeContext) -> Option<R>,
    ) -> Option<R> {
        if matches!(self.from, Target::TradeNode(_))
            || matches!(self.prev, Some(Target::TradeNode(_)))
        {
            return None;
        }
        if self.depth == self.origin.depth {
            return read(self.origin);
        }
        read(&ScopeContext {
            current: self.current.owned()?,
            root: self.origin.root.clone(),
            from: self.from.owned()?,
            prev: self.prev.and_then(Target::owned),
            depth: self.depth,
            event_targets: self.origin.event_targets.clone(),
        })
    }

    /// 解析来源、事件目标或显式引用，并校验实体在当前世界中存在。
    pub(super) fn resolve<'s>(&'s self, w: &'s World, r: &'s ScopeRef) -> Option<Target<'s>> {
        use ScopeRef::*;
        let t = match r {
            Emperor => Target::Country(w.hre.emperor.as_deref()?),
            This => self.current,
            Root => (&self.origin.root).into(),
            From => self.from,
            Prev => self.prev?,
            Owner => Target::Country(w.province(self.current.province()?)?.owner.as_deref()?),
            Controller => Target::Country(
                w.province(self.current.province()?)?
                    .controller
                    .as_deref()?,
            ),
            SeaZone => Target::Province(w.port_sea(self.current.province()?)?),
            HomeTradeNode => Target::TradeNode(w.main_trade_node(self.current.owner(w)?)?),
            Capital => Target::Province(w.country(self.current.owner(w)?)?.capital?),
            ColonialParent => Target::Country(
                &w.diplomacy()
                    .subject(self.current.country()?)
                    .filter(|tie| tie.kind == crate::SubjectKind::Colony)?
                    .overlord,
            ),
            Overlord => Target::Country(super::subject_overlord(w, self.current.country()?)?),
            EventTarget(name) => self
                .origin
                .event_targets
                .get(name)
                .or_else(|| w.script_state.global_event_targets.get(name))?
                .into(),
            GlobalEventTarget(name) => w.script_state.global_event_targets.get(name)?.into(),
            CountryTag(tag) => Target::Country(tag),
            ProvinceId(p) => Target::Province(*p),
        };
        match t {
            Target::TradeNode(id) => {
                w.trade_graph().nodes().get(id)?;
            }
            Target::Country(tag) => {
                w.country(tag)?;
            }
            Target::Province(id) => {
                w.province(id)?;
            }
        }
        Some(t)
    }
}
