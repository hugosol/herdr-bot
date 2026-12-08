//! 会话事件的读写两端与会话内存态。
//!
//! herdr-bot 服务端的「会话」第一次在这里落地：扩展把每个会话的生命周期事件（`register` /
//! `heartbeat` / `state` / `unregister`）都发到同一条 `POST /api/sessions/events`，
//! 服务端把它们写进**进程内**的会话表，并在同一把锁内把浏览器可见的变化发布给订阅者
//! （当前登记的读路径只做只读转发，不重放、不落盘，herdr-bot 重启即清空）。
//! 另由 [`crate::chats::history`] 为通过协议与来源校验的 register 保存持久元数据；历史不恢复当前登记或关机意图。
//!
//! 每个原生身份（agent 类型与 session ID）同时最多有一条登记；同一 Chat 最多一条业务登记。
//! 原生身份切换、注销或过期结束旧登记，不转移其 token，也不清除持久 Chat 角色。
//!
//! 在线与否只由服务端判定：[`SessionPolicy::is_online`] 是唯一判定式，[`SessionPolicy`] 是唯一的阈值来源
//! （启动期由 `[sessions]` 配置给出，缺省在线有效期 10 秒、离线保留期 30 秒），快照（读路径）、写入与
//! 维护扫描共用，避免阈值在两处分叉。
//! 维护扫描（[`SessionsState::scan_expired`]，节奏见 [`EXPIRY_SCAN_INTERVAL`]）把超过在线有效期的行翻为
//! 离线并广播这一可见变化，把超过两个窗口之和的行清除并广播移除；离线行在保留期内保留、不老化，
//! 保留期结束后由这一遍清除，显式 `unregister` 则立即移除。
//!
//! 时刻只从一个地方取：[`Clock`](crate::clock::Clock)。生产路径是进程单调时钟，于是快照、写入与维护
//! 看到的是同一个「现在」；受控时钟把验收里的阈值变成精确时刻。
//!
//! 写入保持同机来源边界。仅注册与可信启动上报无需 token；其余事件先校验当前登记和凭据，再修改会话。
//! 离线保留时仅允许匹配 token 的心跳恢复在线或主动注销。
//!
//! 读侧是同一路径上的 `GET` 长连接（`text/event-stream`），由 [`crate::sessions::observation`] 提供：每次（重）连的
//! 第一帧是**全量快照**（会话 + 关机状态），之后只推增量。读侧不读来源，对局域网全开、不引入 token。
//! 两个方向共用那把锁（写侧在锁内发布可见变化），因此读连接既不需要版本位，也不需要游标或事件日志——
//! 重连即收敛。订阅者落后太多时丢弃错过的增量、重发一帧快照。
//!
//! 本模块负责会话接入、历史记录、membership 原子性与「会话变化 → 共享观察流」的发布。
//! [`crate::sessions::observation`] 提供类型化快照与变化，controllers/sessions_controller.rs
//! 负责 HTTP 解析、响应映射与 SSE 帧；关机安排仍在 [`crate::shutdown`]。

pub mod observation;

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

use crate::clock::{Clock, SystemClock};
use crate::sessions::observation::{Hub, Observation};

/// 缺省在线有效期（秒）：最后一次写入起 10 秒内视为在线。
pub const DEFAULT_ONLINE_SECONDS: u32 = 10;

/// 缺省离线保留期（秒）：上报过期后登记仍保留 30 秒供观察与恢复。
pub const DEFAULT_OFFLINE_RETENTION_SECONDS: u32 = 30;

/// 会话登记的两阶段生命周期：在线有效期 + 离线保留期。
///
/// 两个窗口都以**最后一次被接受的写入**为起点（[`SessionRow::last_seen`]），不另存「首次发现离线」
/// 的时刻：上报年龄 `age <= online` 在线；`online < age <= online + retention` 离线但保留；
/// `age > online + retention` 由维护清除。
///
/// 阈值只有这一处：快照（读路径）、写入与维护扫描都经它判定；两个窗口的和用饱和加法，
/// 因此两个合法窗口相加不会溢出。交付运行时的这一份由启动期配置构建一次
/// （[`crate::config::SessionsConfig::policy`]），无热加载。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionPolicy {
    /// 在线有效期。
    online: Duration,
    /// 离线保留期。
    retention: Duration,
}

impl SessionPolicy {
    /// 由两个已确定的窗口组成一条策略。
    pub const fn new(online: Duration, retention: Duration) -> Self {
        Self { online, retention }
    }

    /// 由两个以秒为单位的窗口组成一条策略（启动期配置的取值单位）。
    pub const fn from_seconds(online: u32, retention: u32) -> Self {
        Self::new(
            Duration::from_secs(online as u64),
            Duration::from_secs(retention as u64),
        )
    }

    /// 在线有效期。
    pub const fn online(&self) -> Duration {
        self.online
    }

    /// 离线保留期。
    pub const fn retention(&self) -> Duration {
        self.retention
    }

    /// 两个窗口之和：上报年龄超过它的登记由维护清除。
    pub const fn expiry(&self) -> Duration {
        self.online.saturating_add(self.retention)
    }

    /// 会话是否在线：上报年龄不超过在线有效期（边界含在在线一侧）。
    pub fn is_online(&self, last_seen: Instant, now: Instant) -> bool {
        now.saturating_duration_since(last_seen) <= self.online
    }

    /// 登记是否已超过两个窗口之和：恰好等于阈值时仍保留，只有超过它才由维护清除。
    pub fn is_expired(&self, last_seen: Instant, now: Instant) -> bool {
        now.saturating_duration_since(last_seen) > self.expiry()
    }
}

impl Default for SessionPolicy {
    /// 缺省策略：在线 10 秒、离线保留 30 秒。
    fn default() -> Self {
        Self::from_seconds(DEFAULT_ONLINE_SECONDS, DEFAULT_OFFLINE_RETENTION_SECONDS)
    }
}

/// 维护扫描的节奏：后台任务每 5s 遍历一次内存会话表。
///
/// 它与 [`SessionPolicy`] 一起给出「离线」与「清除」这两个可见变化的上界：最后一次写入起最迟
/// `online + EXPIRY_SCAN_INTERVAL` 出现离线的 `upsert`，最迟 `online + retention + EXPIRY_SCAN_INTERVAL`
/// 出现清除的 `remove`（缺省策略即约 15s 与约 45s）。节奏不再收紧——更频繁的扫描只让上界变小，
/// 不改变判定。
pub const EXPIRY_SCAN_INTERVAL: Duration = Duration::from_secs(5);

/// agent 状态：恰三个值的封闭枚举。
///
/// 缺省（`None`）表示服务端还没收到任何状态，与三个取值都不是一回事；不引入 `unknown` 哨兵。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StateValue {
    /// 会话在线、agent 没在跑，且本次接入后尚未观察到轮次结束。
    Idle,
    /// agent 正在执行一轮对话。
    Working,
    /// 一次轮次已经结束，会话停下来等用户回应。
    AwaitingInput,
}

/// 浏览器可见的会话视图：面板上一张会话卡显示的全部字段。
///
/// 可空字段缺省即**省略**（不发 `null`）；`pid` 与 `sessionFile` 只存在会话表里备查，不进视图，
/// 因此也不进任何下发帧。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub chat_id: String,
    pub business: bool,
    /// 当前原生会话身份，来自扩展上报的 `sessionId`。
    pub session_id: String,
    /// 会话名，来自注册快照；为空即省略。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_name: Option<String>,
    /// 原生 harness 类型。
    pub agent_type: String,
    /// 会话的工作目录，注册时必填。
    pub cwd: String,
    /// 模型的展示名，来自注册快照；为空即省略。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// 服务端判定的 keepAlive：仍在收到该会话的定时心跳。
    pub online: bool,
    /// agent 状态；缺省表示还没收到过状态。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<StateValue>,
}

/// 会话表里的一行：展示字段、存下备查的字段，以及生命周期字段。
///
/// `session_file`、`pid` 和 token 不公开。`registered_at` 是注册顺序的依据；`online` 与
/// [`SessionPolicy::is_online`] 的判定保持一致，同时是「这个值已经
/// 广播过」的标记（见 [`SessionsState::scan_expired`]）——视图里的在线与否仍按 [`SessionRow::view`] 现算。
struct SessionRow {
    chat_id: String,
    token: String,
    business: bool,
    managed: Option<crate::herdr::launch::ManagedRegistration>,
    session_id: String,
    cwd: String,
    session_name: Option<String>,
    agent_type: String,
    session_file: Option<String>,
    model: Option<String>,
    pid: Option<u32>,
    state: Option<StateValue>,
    last_seen: Instant,
    online: bool,
    registered_at: Instant,
    stamp: AgentStamp,
}

impl SessionRow {
    fn is_native(&self, agent_type: &str, session_id: &str) -> bool {
        self.session_id == session_id && self.agent_type == agent_type
    }

    /// 从当前行取出浏览器可见视图。
    ///
    /// `online` 按 [`SessionPolicy::is_online`] 现算（与写入、维护同一判定），因此维护还没把旗标翻过来时，
    /// 视图也不会假「在线」。
    fn view(&self, now: Instant, policy: SessionPolicy) -> SessionView {
        SessionView {
            chat_id: self.chat_id.clone(),
            business: self.business,
            session_id: self.session_id.clone(),
            session_name: self.session_name.clone(),
            agent_type: self.agent_type.clone(),
            cwd: self.cwd.clone(),
            model: self.model.clone(),
            online: policy.is_online(self.last_seen, now),
            state: self.state,
        }
    }
}

/// 进程内会话表与共享观察流的发布端。
///
/// 会话表放一把 `tokio::sync::Mutex`：写入与（读路径取的）快照在同一把锁下完成，因此帧不需要
/// 版本位、前端不需要重放。临界区只做 map 读写与广播发送，**绝不跨 `.await` 持锁**。
///
/// 发布走共享观察流（[`Hub`]）：会话与关机状态合用同一条读连接，因此这里不再自己持有通道。
///
/// 时刻（[`Clock`]）与窗口（[`SessionPolicy`]）都是构造时注入一次的：交付运行时用启动期配置读到的
/// 窗口与进程单调时钟（`[sessions]` 缺省即 10／30），验收用受控策略与受控时刻，两条路径跑的是同一份判定。
pub struct SessionsState {
    /// 在线有效期与离线保留期：写死在实例里，没有热加载。
    policy: SessionPolicy,
    /// 唯一的时刻来源。
    clock: Arc<dyn Clock>,
    inner: Mutex<Inner>,
    hub: Arc<Hub>,
    chief: std::sync::OnceLock<Arc<crate::chief::Authority>>,
}

struct Inner {
    rows: HashMap<u64, SessionRow>,
    retired_targets: HashMap<u32, RetiredTarget>,
    next_generation: u64,
}

impl Inner {
    fn business_row(&self, chat_id: &str) -> Option<&SessionRow> {
        self.rows.values().find(|row| row.chat_id == chat_id && row.business)
    }

    fn target_row(&self, chat_id: &str, scope: &TargetScope) -> Option<&SessionRow> {
        if matches!(scope, TargetScope::Business | TargetScope::Chat) {
            if let Some(row) = self.business_row(chat_id) { return Some(row); }
            if matches!(scope, TargetScope::Business) { return None; }
        }
        let mut matching = self.rows.values().filter(|row| row.chat_id == chat_id && match scope {
            TargetScope::Native { agent_type, session_id } => row.is_native(agent_type, session_id),
            _ => true,
        });
        let only = matching.next()?;
        matching.next().is_none().then_some(only)
    }
}

/// A released process may register another native session. This is only a
/// candidate for fresh host verification; it does not occupy a Chat/session
/// or grant access to the former registration.
struct RetiredTarget {
    kind: String,
    target: Arc<crate::herdr::LaunchTarget>,
    released_at: Instant,
}

/// 一把锁的临界区内取出的全量视图：按注册顺序升序。
///
/// 先按 `registered_at`、再按接入顺序排序，不受 `HashMap` 迭代顺序影响。tier 排序（在线等待输入置顶、
/// 离线沉底）是前端的事，服务端只给注册顺序。
fn snapshot_locked(inner: &Inner, now: Instant, policy: SessionPolicy) -> Vec<SessionView> {
    let mut rows: Vec<&SessionRow> = inner.rows.values().collect();
    rows.sort_by(|left, right| {
        left.registered_at
            .cmp(&right.registered_at)
            .then_with(|| left.stamp.generation.cmp(&right.stamp.generation))
    });
    rows.into_iter().map(|row| row.view(now, policy)).collect()
}

impl SessionsState {
    /// 缺省策略（在线 10 秒、离线保留 30 秒，等于缺省 `[sessions]` 段）与进程单调时钟上的空会话表。
    ///
    /// 交付运行时不用它，而是用 [`SessionsState::with_policy`] 注入启动期配置读到的窗口；这里保留缺省
    /// 策略的入口，供只需要缺省窗口的调用方与用例使用。v1 不落盘。
    pub fn new() -> Self {
        Self::with_policy(SessionPolicy::default())
    }

    /// 使用指定窗口策略、进程单调时钟的空会话表：启动期配置读入一次，此后不再重新读取。
    ///
    /// 交付运行时（`main.rs`）与 [`crate::app_with_power_off`] 都用 `config.sessions.policy()` 建表，
    /// 因此实例里只有一份启动期读到的窗口。
    pub fn with_policy(policy: SessionPolicy) -> Self {
        Self::with_policy_and_clock(policy, Arc::new(SystemClock))
    }

    /// 使用指定窗口策略与指定时刻来源的空会话表。
    ///
    /// 时刻注入是内部组织（见 [`crate::clock`]）：受控时刻让验收把窗口边界变成精确时刻，
    /// 交付运行时的装配与它完全同一份判定。
    pub fn with_policy_and_clock(policy: SessionPolicy, clock: Arc<dyn Clock>) -> Self {
        Self {
            policy,
            clock,
            inner: Mutex::new(Inner {
                rows: HashMap::new(),
                retired_targets: HashMap::new(),
                next_generation: 0,
            }),
            hub: Arc::new(Hub::new()),
            chief: std::sync::OnceLock::new(),
        }
    }

    /// 本实例生效的窗口策略。
    pub(crate) fn attach_chief(&self, chief: Arc<crate::chief::Authority>) {
        assert!(self.chief.set(chief).is_ok(), "session table belongs to one backend authority");
    }

    pub fn policy(&self) -> SessionPolicy {
        self.policy
    }

    /// 唯一的时刻来源：快照、写入与维护都经它取「现在」。
    fn now(&self) -> Instant {
        self.clock.now()
    }

    pub(crate) fn clock(&self) -> Arc<dyn Clock> {
        Arc::clone(&self.clock)
    }

    /// 共享观察流的发布端：读路径从这里订阅，关机安排也把同一份通道交给它的读连接。
    pub fn observation(&self) -> Arc<Hub> {
        Arc::clone(&self.hub)
    }

    /// 当前全部会话的最新视图，按注册顺序升序。
    ///
    /// 在线与否按 [`SessionPolicy::is_online`] 现算，因此订阅者落后太多时重发的快照不会假「在线」，
    /// 也不需要维护扫描先跑过一轮。已被维护清除的登记不在其中。
    pub async fn snapshot(&self) -> Vec<SessionView> {
        self.with_snapshot(|views| views).await
    }

    pub(crate) async fn with_snapshot<T>(&self, assess: impl FnOnce(Vec<SessionView>) -> T) -> T {
        let inner = self.inner.lock().await;
        assess(snapshot_locked(&inner, self.now(), self.policy))
    }

    /// 跑一遍维护：把与判定不一致的行翻正、把超过两个窗口之和的登记清除，并广播这些可见变化。
    ///
    /// 判定只有一处（[`SessionPolicy`]）：扫描只做「把行的 `online` 旗标对齐到在线判定」与
    /// 「清除上报年龄超过 `online + retention` 的行」，因此不会出现第二处阈值，也不会对仍在窗口内的行
    /// 误翻或误删。
    ///
    /// 时刻来自实例自己的时钟（生产路径即当前时刻），因此这一遍与写入、快照看到的是同一个「现在」；
    /// 受控时钟让过期与清除的观察不需要真的等窗口过去。
    ///
    /// 只广播**变化**：窗口内的行什么也不发，已经翻过的行再扫一遍也不重复发——行自己的 `online` 就是
    /// 「这个值已经广播过」的标记。反过来，刷新与恢复在线是写入路径的事：任何被接受的写事件都把
    /// `last_seen` 与 `online` 一起刷到当下。
    ///
    /// 清除是**唯一**的自动移除路径（超过两个窗口之和），显式 `unregister` 则立即移除；离线行本身在保留期
    /// 内不老化、不移除。
    pub async fn scan_expired(&self) {
        let chief = self.chief.get();
        let _membership = match chief { Some(chief) => Some(chief.membership.lock().await), None => None };
        let policy = self.policy;
        let now = self.now();
        // 整次扫描在一把锁内完成：map 读写与广播发送都不跨 `.await`，广播顺序与可见变化的发生顺序一致。
        let mut inner = self.inner.lock().await;
        inner.retired_targets.retain(|_, target| !policy.is_expired(target.released_at, now));
        let mut flipped = Vec::new();
        let mut expired = Vec::new();
        for (&generation, row) in inner.rows.iter_mut() {
            if policy.is_expired(row.last_seen, now) {
                expired.push(generation);
                continue;
            }
            let online = policy.is_online(row.last_seen, now);
            if row.online == online {
                continue;
            }
            row.online = online;
            flipped.push(row.view(now, policy));
        }
        for generation in expired {
            let row = inner.rows.remove(&generation).expect("expired row");
            if let Some(managed) = row.managed { managed.revoke(); }
            self.hub.publish(Observation::SessionRemove { chat_id: row.chat_id, agent_type: row.agent_type, session_id: row.session_id });
        }
        for view in flipped {
            self.hub.publish(Observation::SessionUpsert(view));
        }
    }

    pub(crate) async fn check_occupancy(&self, chat_id: &str, kind: &str, session_id: &str, business: bool) -> Result<(), SessionEventError> {
        let inner = self.inner.lock().await;
        if inner.rows.values().any(|row| row.is_native(kind, session_id)) {
            return Err(SessionEventError::SessionOccupied);
        }
        if business && inner.business_row(chat_id).is_some() {
            return Err(SessionEventError::ChatOccupied);
        }
        Ok(())
    }

    pub(crate) async fn target(&self, herdr: &crate::herdr::HerdrClient, chat_id: &str) -> Result<Option<Arc<crate::herdr::LaunchTarget>>, crate::herdr::HerdrError> {
        let Some(verified) = self.verify_target(herdr, chat_id).await? else { return Ok(None); };
        Ok(self.current_target(chat_id, verified).await)
    }

    /// Every online, managed target belonging to one Chat. Auto-close uses
    /// this instead of picking a single business target: the Chat may have
    /// several sessions (business/native, reconnect/fork), and all of their
    /// tabs belong to the completed node's Chat.
    pub(crate) async fn targets_for_chat(
        &self, herdr: &crate::herdr::HerdrClient, chat_id: &str,
    ) -> Result<Vec<Arc<crate::herdr::LaunchTarget>>, crate::herdr::HerdrError> {
        let now = self.now();
        let rows: Vec<_> = {
            let inner = self.inner.lock().await;
            inner.rows.values()
                .filter(|row| row.chat_id == chat_id && self.policy.is_online(row.last_seen, now))
                .filter_map(|row| {
                    let target = row.managed.as_ref()?.target()?;
                    let pid = row.pid?;
                    Some((Arc::clone(target), row.agent_type.clone(), row.cwd.clone(), pid,
                        row.session_id.clone(), row.session_file.clone()))
                })
                .collect()
        };
        let mut targets = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (target, kind, cwd, pid, session_id, session_file) in rows {
            let key = (target.is_app(), target.location.workspace_id.clone(),
                target.location.tab_id.clone(), target.location.pane_id.clone());
            if !seen.insert(key) { continue; }
            match target.verify(herdr, &kind, &cwd, pid, &session_id, session_file.as_deref()).await {
                Ok(_) => targets.push(target),
                Err(crate::herdr::LaunchVerificationError::Ended) => {},
                Err(error) => return Err(error.into()),
            }
        }
        Ok(targets)
    }

    pub(crate) async fn verify_target(&self, herdr: &crate::herdr::HerdrClient, chat_id: &str) -> Result<Option<VerifiedTarget>, crate::herdr::HerdrError> {
        self.verify_selected_target(herdr, chat_id, TargetScope::Business).await
    }

    pub(crate) async fn verify_chat_target(&self, herdr: &crate::herdr::HerdrClient, chat_id: &str) -> Result<Option<VerifiedTarget>, crate::herdr::HerdrError> {
        self.verify_selected_target(herdr, chat_id, TargetScope::Chat).await
    }

    pub(crate) async fn native_target(&self, herdr: &crate::herdr::HerdrClient, native: crate::chats::history::RecordSelector) -> Result<Option<Arc<crate::herdr::LaunchTarget>>, crate::herdr::HerdrError> {
        let crate::chats::history::RecordSelector { chat_id, agent_type, session_id } = native;
        let Some(verified) = self.verify_selected_target(herdr, &chat_id, TargetScope::Native { agent_type, session_id }).await? else { return Ok(None); };
        Ok(self.current_target(&chat_id, verified).await)
    }

    async fn verify_selected_target(&self, herdr: &crate::herdr::HerdrClient, chat_id: &str, scope: TargetScope) -> Result<Option<VerifiedTarget>, crate::herdr::HerdrError> {
        let (target, stamp, kind, cwd, pid, session_id, session_file) = {
            let inner = self.inner.lock().await;
            let Some(row) = inner.target_row(chat_id, &scope).filter(|row| self.policy.is_online(row.last_seen, self.now())) else { return Ok(None); };
            let Some(target) = row.managed.as_ref().and_then(|managed| managed.target()) else { return Ok(None); };
            let Some(pid) = row.pid else { return Ok(None); };
            (Arc::clone(target), row.stamp, row.agent_type.clone(), row.cwd.clone(), pid, row.session_id.clone(), row.session_file.clone())
        };
        match target.verify(herdr, &kind, &cwd, pid, &session_id, session_file.as_deref()).await {
            Ok(_) => {},
            Err(crate::herdr::LaunchVerificationError::Ended) => return Ok(None),
            Err(error) => return Err(error.into()),
        }
        Ok(Some(VerifiedTarget { target, stamp, cwd, session_file, scope }))
    }

    pub(crate) async fn current_target(&self, chat_id: &str, verified: VerifiedTarget) -> Option<Arc<crate::herdr::LaunchTarget>> {
        let inner = self.inner.lock().await;
        self.current_target_row(&inner, chat_id, &verified, self.now())?;
        Some(verified.target)
    }

    fn current_target_row<'a>(&self, inner: &'a Inner, chat_id: &str, verified: &VerifiedTarget, now: Instant) -> Option<&'a SessionRow> {
        inner.target_row(chat_id, &verified.scope).filter(|row| row.stamp == verified.stamp
            && row.cwd == verified.cwd && row.session_file == verified.session_file
            && self.policy.is_online(row.last_seen, now))
    }

    pub(crate) async fn target_registration(&self, herdr: &crate::herdr::HerdrClient, chat_id: &str, native: Option<(&str, &str)>) -> Result<Option<(Arc<crate::herdr::LaunchTarget>, SessionView)>, crate::herdr::HerdrError> {
        let scope = native.map_or(TargetScope::Business, |(agent_type, session_id)| TargetScope::Native {
            agent_type: agent_type.to_owned(), session_id: session_id.to_owned(),
        });
        let Some(verified) = self.verify_selected_target(herdr, chat_id, scope).await? else { return Ok(None); };
        let inner = self.inner.lock().await;
        let now = self.now();
        let Some(row) = self.current_target_row(&inner, chat_id, &verified, now) else { return Ok(None); };
        Ok(Some((verified.target, row.view(now, self.policy))))
    }

    pub(crate) async fn authenticate(&self, credentials: Credentials<'_>) -> Result<AgentAuth, SessionEventError> {
        let inner = self.inner.lock().await;
        let now = self.now();
        let row = self.checked(&inner, credentials, now, false)?;
        if !row.business { return Err(SessionEventError::InvalidCredentials); }
        if !self.policy.is_online(row.last_seen, now) { return Err(SessionEventError::Offline); }
        Ok(AgentAuth { chat_id: row.chat_id.clone(), stamp: row.stamp })
    }

    pub(crate) async fn recheck(&self, chat_id: &str, stamp: AgentStamp) -> Result<(), SessionEventError> {
        let inner = self.inner.lock().await;
        let now = self.now();
        let row = inner.rows.get(&stamp.generation)
            .filter(|row| row.chat_id == chat_id && row.stamp == stamp && !self.policy.is_expired(row.last_seen, now))
            .ok_or(SessionEventError::InvalidCredentials)?;
        if !self.policy.is_online(row.last_seen, now) { return Err(SessionEventError::Offline); }
        Ok(())
    }

    fn checked<'a>(&self, inner: &'a Inner, credentials: Credentials<'_>, now: Instant, online: bool) -> Result<&'a SessionRow, SessionEventError> {
        let row = inner.rows.values().find(|row| {
            row.chat_id == credentials.chat_id && row.token.len() == credentials.token.len()
                && row.token.bytes().zip(credentials.token.bytes())
                    .fold(0, |diff, (expected, supplied)| diff | (expected ^ supplied)) == 0
        }).filter(|row| !self.policy.is_expired(row.last_seen, now))
            .ok_or(SessionEventError::InvalidCredentials)?;
        if online && !self.policy.is_online(row.last_seen, now) { return Err(SessionEventError::Offline); }
        Ok(row)
    }
}

/// 启动时钟驱动的会话维护：每 [`EXPIRY_SCAN_INTERVAL`] 跑一遍维护，随后让关机域重判监听集合。
///
/// 由主入口在监听绑定成功之后调用，router 构造不 spawn 任何任务：构造一个应用不产生后台行为，
/// 维护是「服务已经在监听」之后的事。
///
/// 两件事必须成对发生：维护这一遍把超过在线有效期的行翻为离线、把超过两个窗口之和的登记清除并广播，
/// 重判随后按**当前登记**校正监听集合——登记已经不存在的成员必须同步移出，而仅仅离线的成员要保留。
/// **没有事件**的那些变化（上报过期与登记清除）只有靠这一遍才会被发现；有事件的路径由写入端点自己
/// 立即重判，不依赖这里的节奏。
///
/// 维护是纯内存遍历（没有 I/O、没有 `Result`），构造上不可失败，因此循环里没有错误分支，也不需要
/// watchdog；服务器关停时随运行时一起结束。
pub fn spawn_expiry_scan(
    sessions: Arc<SessionsState>,
    shutdown: Arc<crate::shutdown::ShutdownState>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(EXPIRY_SCAN_INTERVAL);
        loop {
            ticker.tick().await;
            sessions.scan_expired().await;
            shutdown.sessions_changed().await;
        }
    })
}

pub(crate) fn is_local_source(ip: IpAddr) -> bool {
    ip.is_loopback() || if_addrs::get_if_addrs()
        .is_ok_and(|interfaces| interfaces.iter().any(|interface| interface.addr.ip() == ip))
}

pub(crate) fn authorize_source(ip: IpAddr) -> Result<(), SessionEventError> {
    if is_local_source(ip) { Ok(()) } else { Err(SessionEventError::Forbidden) }
}

mod events;
pub(crate) use events::{SessionEvent, SessionEventError, accept_event};

pub(crate) struct Credentials<'a> {
    pub(crate) chat_id: &'a str,
    pub(crate) token: &'a str,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct AgentStamp {
    generation: u64,
    native_revision: u64,
}

enum TargetScope { Business, Chat, Native { agent_type: String, session_id: String } }

pub(crate) struct VerifiedTarget {
    scope: TargetScope,
    target: Arc<crate::herdr::LaunchTarget>,
    stamp: AgentStamp,
    cwd: String,
    session_file: Option<String>,
}

pub(crate) struct AgentAuth {
    pub(crate) chat_id: String,
    pub(crate) stamp: AgentStamp,
}
