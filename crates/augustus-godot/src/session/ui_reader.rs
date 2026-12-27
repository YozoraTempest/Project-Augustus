// SPDX-License-Identifier: GPL-3.0-only

use std::{
    cell::OnceCell,
    sync::{Arc, mpsc},
    thread::{self, JoinHandle},
};

use super::{AugustusSession, GameDate, OpeningWorld, core_revision};
use augustus_core::World;
use godot::prelude::*;

type Job = Box<dyn FnOnce() + Send>;

pub(super) fn version(
    session: &AugustusSession,
    world: &OpeningWorld,
    date: GameDate,
) -> (u64, u64, u64) {
    let version = session
        .ui_read_version
        .observe(core_revision(Some(world)), Some(date));
    (
        version.epoch,
        version.revision,
        world.state().player_visibility_revision(),
    )
}

/// 本地窗口读取同一时刻的世界。换局、换席或可见范围变化时作废，普通日结只限制缓存写回。
/// 返回主线程领取结果的回调；联机或没有可用的后台线程时由调用方走原查询。
pub(super) fn local<T: Send + 'static>(
    handle: &Gd<AugustusSession>,
    read: impl FnOnce(&World, &str, GameDate) -> T + Send + 'static,
    mut publish: impl FnMut(&AugustusSession, &OpeningWorld, &str, bool, T) -> VarDictionary + 'static,
) -> Option<Callable> {
    let session = handle.bind();
    if session.room.is_some() {
        return None;
    }
    let world = session.world.as_ref()?;
    let country = session.player_country.clone()?;
    let date = session.world_date(world);
    let key = version(&session, world, date);
    let state = world.state().clone();
    let owner = handle.clone();
    session.ui_reader.submit(
        move || (read(&state, &country, date), country),
        move |(data, tag)| {
            let session = owner.bind();
            let Some(world) = &session.world else {
                return VarDictionary::new().to_variant();
            };
            let now = version(&session, world, session.world_date(world));
            if now.0 != key.0
                || now.2 != key.2
                || session.room.is_some()
                || session.player_country.as_ref() != Some(&tag)
            {
                return VarDictionary::new().to_variant();
            }
            publish(&session, world, &tag, now == key, data).to_variant()
        },
    )
}

/// 界面调度器的原生读取通道。计算线程只接触只读快照，Godot 对象留在主线程。
#[derive(Default)]
pub(crate) struct Reader {
    worker: OnceCell<(mpsc::Sender<Job>, JoinHandle<()>)>,
}

impl Reader {
    /// 将只读计算 `read` 排队，返回主线程回调。未完成时返回空值，完成时由 `publish` 转换数据。
    /// 窗口关闭会释放回调，尚未开始的计算随之取消。
    pub(crate) fn submit<T: Send + 'static>(
        &self,
        read: impl FnOnce() -> T + Send + 'static,
        mut publish: impl FnMut(T) -> Variant + 'static,
    ) -> Option<Callable> {
        if self.worker.get().is_none() {
            let (send, jobs) = mpsc::channel::<Job>();
            let worker = thread::Builder::new()
                .name("augustus-ui-read".into())
                .spawn(move || {
                    for job in jobs {
                        job();
                    }
                })
                .ok()?;
            self.worker.set((send, worker)).ok()?;
        }
        let (send, result) = mpsc::channel();
        let ticket = Arc::new(());
        let live = Arc::downgrade(&ticket);
        let (queue, _) = self.worker.get()?;
        queue
            .send(Box::new(move || {
                if live.strong_count() != 0 {
                    let _ = send.send(read());
                }
            }))
            .ok()?;
        Some(Callable::from_fn("ui_read", move |_| {
            let _keep = &ticket;
            match result.try_recv() {
                Ok(value) => publish(value),
                Err(mpsc::TryRecvError::Empty) => Variant::nil(),
                Err(mpsc::TryRecvError::Disconnected) => {
                    godot_error!("界面读取线程已退出");
                    VarDictionary::new().to_variant()
                }
            }
        }))
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some((send, worker)) = self.worker.take() {
            drop(send);
            let _ = worker.join();
        }
    }
}
