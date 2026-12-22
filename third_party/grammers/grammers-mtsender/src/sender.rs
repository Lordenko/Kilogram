// Copyright 2020 - developers of the `grammers` project.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, SystemTime};
use std::{io, thread};

use grammers_crypto::AuthKey;
use grammers_mtproto::authentication::{Finished, KeyRequest};
use grammers_mtproto::pfs::Binding;
use grammers_mtproto::transport::Transport;
use grammers_mtproto::{MAX_REQUEST_SIZE, mtp};
use grammers_mtproto::{MsgId, authentication, connection};
use grammers_session::updates::UpdatesLike;
use grammers_tl_types::{self as tl, Deserializable, RemoteCall};
use tl::Serializable;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::oneshot;
use tokio::sync::oneshot::error::TryRecvError;
use tokio::time::{Instant, sleep_until};
use tracing::{debug, error, info, trace, warn};

use crate::RpcError;
use crate::errors::{InvocationError, ReadError};
use crate::net::{NetStream, ServerAddr};

/// Every how often are pings sent?
const PING_DELAY: Duration = Duration::from_secs(60);

/// After how many seconds should the server close the connection when we send a ping?
///
/// What this value essentially means is that we have `NO_PING_DISCONNECT - PING_DELAY` seconds
/// to keep sending pings, or the server will close the connection.
///
/// Pings ensure the connection is kept active, and the delayed disconnect ensures the messages
/// are getting through consistently enough.
const NO_PING_DISCONNECT: i32 = 75;

/// Generate a "random" ping ID.
fn generate_random_id() -> i64 {
    static LAST_ID: AtomicI64 = AtomicI64::new(0);

    while LAST_ID.load(Ordering::SeqCst) == 0 {
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as i64);

        if LAST_ID
            .compare_exchange(0, now, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            thread::yield_now();
        }
    }

    LAST_ID.fetch_add(1, Ordering::SeqCst)
}

/// Manages enqueuing requests, matching them to their response, and IO.
pub struct Sender<T: Transport, M: mtp::Mtp> {
    stream: NetStream,
    addr: ServerAddr,
    state: connection::State<T, M>,
    requests: Vec<Request>,
    next_ping: Instant,
    /// Чи прийшло щось після останнього ping.
    heard: bool,
}

/// Тіло відповіді — ще не розібране — або чому її немає.
pub type RawResult = Result<Vec<u8>, InvocationError>;

struct Request {
    body: Vec<u8>,
    state: RequestState,
    result: oneshot::Sender<RawResult>,
}

#[derive(Clone, Debug)]
struct MsgIdPair {
    msg_id: MsgId,
    container_msg_id: MsgId,
}

enum RequestState {
    NotSerialized,
    Serialized(MsgIdPair),
    Sent(MsgIdPair),
}

impl MsgIdPair {
    fn new(msg_id: MsgId) -> Self {
        Self {
            msg_id,
            container_msg_id: msg_id, // by default, no container (so the last msg_id is itself)
        }
    }
}

impl<T: Transport, M: mtp::Mtp> Sender<T, M> {
    /// Create a new connection using the specified transport, MTP state and server address.
    ///
    /// Note that this does not attempt to invoke [`tl::functions::InitConnection`].
    /// It will simply open a new socket connection to the provided address.
    pub async fn connect(transport: T, mtp: M, addr: ServerAddr) -> Result<Self, io::Error> {
        let stream = NetStream::connect(&addr).await?;
        Ok(Self {
            stream,
            addr,
            state: connection::State::new(transport, mtp),
            requests: vec![],
            next_ping: Instant::now() + PING_DELAY,
            heard: true,
        })
    }

    /// Shutdown the connection.
    ///
    /// Any further [`Self::invoke`] or [`Self::step`] will return an error.
    /// This method is useful if one wants to explicitly handle on-close errors.
    pub async fn disconnect(&mut self) -> io::Result<()> {
        self.stream.disconnect().await
    }

    /// Serializes the given request, enqueues it to the internal buffer,
    /// and repeatedly calls [`Self::step`] until a response for it is received.
    pub async fn invoke<R: RemoteCall>(
        &mut self,
        request: &R,
    ) -> Result<R::Return, InvocationError> {
        let body = request.to_bytes();
        let rx = self.enqueue(body)?;
        self.step_until_receive(rx)
            .await
            .and_then(|vec| R::Return::from_bytes(&vec).map_err(|err| err.into()))
    }

    /// Кладе запит у чергу; відповідь прийде, доки хтось викликає [`Self::step`].
    pub fn enqueue(
        &mut self,
        body: Vec<u8>,
    ) -> Result<oneshot::Receiver<RawResult>, InvocationError> {
        // Довше сервер відповідає розривом, а коротше чи не кратне 4 — не TL.
        if body.len() > MAX_REQUEST_SIZE || body.len() < 4 || !body.len().is_multiple_of(4) {
            return Err(InvocationError::Dropped("request body has a wrong size"));
        }
        debug!(
            "enqueueing request {} to be serialized",
            tl::name_for_id(first_id(&body))
        );

        let (result, rx) = oneshot::channel();
        self.requests.push(Request {
            body,
            state: RequestState::NotSerialized,
            result,
        });
        Ok(rx)
    }

    /// Скільки запитів ще без відповіді.
    pub fn pending(&self) -> usize {
        self.requests.len()
    }

    /// Забуває запити без відповіді: у них може бути текст повідомлень, а з'єднання переживає
    /// блокування. Зашифроване й уже покладене на відправку однаково піде.
    pub fn forget_requests(&mut self) {
        self.requests = Vec::new();
    }

    async fn step_until_receive(
        &mut self,
        mut rx: oneshot::Receiver<Result<Vec<u8>, InvocationError>>,
    ) -> Result<Vec<u8>, InvocationError> {
        loop {
            self.step().await?;
            match rx.try_recv() {
                Ok(x) => break x,
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Closed) => {
                    break Err(InvocationError::Dropped("request was dropped"));
                }
            }
        }
    }

    /// Step network events, writing and reading at the same time.
    ///
    /// Updates received during this step, if any, are returned.
    ///
    /// If an error is returned, the connection should be treated
    /// as dead and the sender instance recreated.
    pub async fn step(&mut self) -> Result<Vec<UpdatesLike>, ReadError> {
        self.try_fill_write();

        let (mut reader, mut writer) = self.stream.split();
        let sleep = sleep_until(self.next_ping);
        let (read, write) = self.state.io_buffers();

        trace!(
            "reading bytes and sending up to {} bytes via network",
            write.len()
        );
        let res = tokio::select! {
            n = reader.read(read) => {
                n.map_err(ReadError::Io).and_then(|n| self.on_net_read(n))
            }
            n = writer.write(write), if !write.is_empty() => {
                n.map_err(ReadError::Io).map(|n| {
                    self.on_net_write(n);
                    Vec::new()
                })
            }
            _ = sleep => {
                if self.heard {
                    self.on_ping_timeout();
                    Ok(Vec::new())
                } else {
                    // На попередній ping ніхто не відповів: після сну чи зміни мережі TCP мовчав
                    // би ще чверть години.
                    Err(ReadError::Io(io::ErrorKind::TimedOut.into()))
                }
            }
        };

        match res {
            Ok(ok) => Ok(ok),
            Err(err) => {
                self.on_error(&err);
                Err(err)
            }
        }
    }

    /// Setup the write buffer for the transport, unless a write is already pending.
    fn try_fill_write(&mut self) {
        if !self.state.can_buffer_requests() {
            return;
        }

        // TODO add a test to make sure we only ever send the same request once
        for request in self
            .requests
            .iter_mut()
            .filter(|r| matches!(r.state, RequestState::NotSerialized))
        {
            if let Some(msg_id) = self.state.buffer_request(&request.body) {
                // Note how only NotSerialized become Serialized.
                // Nasty bugs that take ~2h to find occur otherwise!
                // (e.g. infinite loops leading to transport flood.)
                request.state = RequestState::Serialized(MsgIdPair::new(msg_id));
            } else {
                break;
            }
        }

        if let Some(container_msg_id) = self.state.pack_outgoing_buffer() {
            for request in self.requests.iter_mut() {
                match request.state {
                    RequestState::Serialized(ref mut pair) => {
                        pair.container_msg_id = container_msg_id;
                    }
                    RequestState::NotSerialized | RequestState::Sent(..) => {}
                }
            }
        }
    }

    /// Handle `n` more read bytes being ready to process by the transport.
    ///
    /// This won't cause `ReadError::Io`, but yet another enum would be overkill.
    fn on_net_read(&mut self, n: usize) -> Result<Vec<UpdatesLike>, ReadError> {
        self.state.handle_net_read(n)?;
        self.heard = true;

        // TODO the buffer might have multiple transport packets, what should happen with the
        // updates successfully read if subsequent packets fail to be deserialized properly?
        let mut updates = Vec::new();
        while let Some(result) = self.state.unpack_next() {
            self.process_mtp_buffer(result?, &mut updates);
        }
        Ok(updates)
    }

    /// Handle `n` more written bytes being ready to process by the transport.
    fn on_net_write(&mut self, n: usize) {
        if self.state.handle_net_write(n) {
            for req in self.requests.iter_mut() {
                match &req.state {
                    RequestState::NotSerialized | RequestState::Sent(_) => {}
                    RequestState::Serialized(pair) => {
                        debug!(?pair, "sent request with");
                        req.state = RequestState::Sent(pair.clone());
                    }
                }
            }
        }
    }

    /// Handle a ping timeout, meaning we need to enqueue a new ping request.
    fn on_ping_timeout(&mut self) {
        let ping_id = generate_random_id();
        debug!("enqueueing keepalive ping {}", ping_id);
        // Відповідь нікому не потрібна: досить, що вона прийшла.
        let _ = self.enqueue(
            tl::functions::PingDelayDisconnect {
                ping_id,
                disconnect_delay: NO_PING_DISCONNECT,
            }
            .to_bytes(),
        );
        self.next_ping = Instant::now() + PING_DELAY;
        self.heard = false;
    }

    /// Handle errors that occured while performing I/O.
    fn on_error(&mut self, error: &ReadError) {
        warn!(
            "marking all {} request(s) as failed: {}",
            self.requests.len(),
            &error
        );

        self.requests
            .drain(..)
            .for_each(|r| drop(r.result.send(Err(InvocationError::from(error.clone())))));
    }

    /// Process the result of deserializing an MTP buffer.
    fn process_mtp_buffer(
        &mut self,
        results: Vec<mtp::Deserialization>,
        updates: &mut Vec<UpdatesLike>,
    ) {
        for result in results {
            match result {
                mtp::Deserialization::OwnUpdate { msg_id, update } => {
                    self.process_own_update(updates, msg_id, update)
                }
                mtp::Deserialization::Update(update) => self.process_update(updates, update),
                mtp::Deserialization::RpcResult(result) => self.process_result(result),
                mtp::Deserialization::RpcError(error) => self.process_error(error),
                mtp::Deserialization::BadMessage(bad_msg) => self.process_bad_message(bad_msg),
                mtp::Deserialization::Failure(failure) => self.process_deserialize_error(failure),
            }
        }
    }

    fn process_own_update(
        &mut self,
        updates: &mut Vec<UpdatesLike>,
        msg_id: MsgId,
        update: Vec<u8>,
    ) {
        match (
            UpdatesLike::from_bytes(&update),
            self.peek_request(msg_id).and_then(|request| {
                tl::functions::messages::SendMessage::from_boxed_bytes(&request.body).ok()
            }),
        ) {
            (
                Ok(UpdatesLike::Updates(tl::enums::Updates::UpdateShortSentMessage(u))),
                Some(request),
            ) => {
                // As far as I know, UpdateShortSentMessage can only occur from SendMessage.
                // If that's not the case, new variants with additional requests should be added.
                updates.push(UpdatesLike::ShortSentMessage { request, update: u })
            }
            (Ok(UpdatesLike::AffectedMessages(affected)), _) => {
                // Check if the original request targeted a channel (e.g. channels.deleteMessages).
                // If so, the pts belongs to that channel, not the common/user pts sequence.
                let channel_id = self
                    .peek_request(msg_id)
                    .and_then(|request| {
                        tl::functions::channels::DeleteMessages::from_boxed_bytes(&request.body)
                            .ok()
                    })
                    .and_then(|request| match request.channel {
                        tl::enums::InputChannel::Channel(c) => Some((c.channel_id, request.id)),
                        _ => None,
                    });
                if let Some((channel_id, message_ids)) = channel_id {
                    updates.push(UpdatesLike::AffectedChannelMessages {
                        affected,
                        channel_id,
                        message_ids,
                    });
                } else {
                    updates.push(UpdatesLike::AffectedMessages(affected));
                }
            }
            (Ok(u), _) => {
                // In the future, we might want to flag "updates produced by the client" somehow.
                // This would be the starting place to do it.
                updates.push(u);
            }
            (Err(e), _) => {
                // This shouldn't happen. We just made the request, so they shouldn't be stale.
                // If the request failed with a failed-to-deserialize error, callers will handle it.
                warn!("telegram responded with updates that failed to be deserialized: {e}")
            }
        }
    }

    fn process_update(&mut self, updates: &mut Vec<UpdatesLike>, update: Vec<u8>) {
        match UpdatesLike::from_bytes(&update) {
            Ok(u) => updates.push(u),
            Err(e) => {
                // These are to be treated as a gap.
                // > Manually obtaining updates through [get difference] is required in the following situations:
                // > […] Incorrect update: the client cannot deserialize the received data.
                warn!("telegram sent updates that failed to be deserialized: {e}");
                updates.push(UpdatesLike::MalformedUpdates);
            }
        }
    }

    fn process_result(&mut self, result: mtp::RpcResult) {
        if let Some(req) = self.pop_request(result.msg_id) {
            let x = result.body;
            debug!(
                res_name = tl::name_for_id(first_id(&x)),
                request = ?result.msg_id,
                "got result",
            );
            drop(req.result.send(Ok(x)));
        } else {
            info!(
                result = ?result.msg_id,
                "got rpc result but no such request is saved",
            );
        }
    }

    fn process_error(&mut self, error: mtp::RpcResultError) {
        if let Some(req) = self.pop_request(error.msg_id) {
            debug!(error = ?error.error, "got rpc error");
            drop(req.result.send(Err(InvocationError::Rpc(
                RpcError::from(error.error).with_caused_by(first_id(&req.body)),
            ))));
        } else {
            info!(
                error = ?error.msg_id,
                "got rpc error but no such request is saved",
            );
        }
    }

    fn process_bad_message(&mut self, bad_msg: mtp::BadMessage) {
        for i in (0..self.requests.len()).rev() {
            match &self.requests[i].state {
                // На ще не надіслане сервер відповідати не може: вигадану відповідь ігноруємо.
                RequestState::Sent(pair)
                    if pair.msg_id == bad_msg.msg_id || pair.container_msg_id == bad_msg.msg_id =>
                {
                    // TODO add a test to make sure we resend the request
                    if self.requests[i].body.is_empty() {
                        // Прив'язка ключа підписана разом із `msg_id`: з новим вона недійсна,
                        // тож повторює її той, хто підписав.
                        let req = self.requests.swap_remove(i);
                        drop(req.result.send(Err(InvocationError::Dropped(
                            "binding was refused; sign or send it again",
                        ))));
                    } else if bad_msg.retryable() {
                        info!(
                            request = ?pair.msg_id,
                            "{}; re-sending request",
                            bad_msg.description(),
                        );

                        // TODO check if actually retryable first!
                        self.requests[i].state = RequestState::NotSerialized;
                    } else {
                        if bad_msg.fatal() {
                            error!(
                                request = ?pair.msg_id,
                                "{}; cannot retry request",
                                bad_msg.description(),
                            );
                        } else {
                            warn!(
                                request = ?pair.msg_id,
                                "{}; cannot retry request",
                                bad_msg.description(),
                            );
                        }
                        let req = self.requests.swap_remove(i);
                        drop(req.result.send(Err(InvocationError::Dropped(
                            "response was non-retryable bad msg",
                        ))));
                    }
                }
                _ => {}
            }
        }
    }

    fn process_deserialize_error(&mut self, failure: mtp::DeserializationFailure) {
        if let Some(req) = self.pop_request(failure.msg_id) {
            debug!(error = ?failure.error, "got deserialization failure");
            drop(req.result.send(Err(InvocationError::from(failure.error))));
        } else {
            info!(
                error = ?failure.error,
                "got deserialization failure but no such request is saved",
            );
        }
    }

    fn peek_request(&mut self, msg_id: MsgId) -> Option<&Request> {
        self.requests.iter().find(|request| match request.state {
            RequestState::NotSerialized => false,
            RequestState::Serialized(MsgIdPair { msg_id: m, .. }) => m == msg_id,
            RequestState::Sent(MsgIdPair { msg_id: m, .. }) => m == msg_id,
        })
    }

    fn pop_request(&mut self, msg_id: MsgId) -> Option<Request> {
        for i in 0..self.requests.len() {
            match &self.requests[i].state {
                RequestState::Sent(pair) if pair.msg_id == msg_id => {
                    return Some(self.requests.swap_remove(i));
                }
                _ => {}
            }
        }

        None
    }
}

/// Перші чотири байти — конструктор TL; 0 — коли їх немає.
fn first_id(body: &[u8]) -> u32 {
    body.first_chunk().map_or(0, |id| u32::from_le_bytes(*id))
}

impl<T: Transport> Sender<T, mtp::Plain> {
    /// Домовляється з сервером про новий ключ. На одному з'єднанні — скільки завгодно ключів
    /// поспіль.
    pub async fn create_key(&mut self, key: KeyRequest) -> Result<Finished, InvocationError> {
        let (request, data) = authentication::step1()?;
        let response = self.invoke(&request).await?;
        let (request, data) = authentication::step2(data, response, key)?;
        let response = self.invoke(&request).await?;
        let (request, data) = authentication::step3(data, response)?;
        let response = self.invoke(&request).await?;
        Ok(authentication::create_key(data, response)?)
    }

    /// Далі — тим самим з'єднанням, але вже зашифровано.
    pub fn into_encrypted(self, mtp: mtp::Encrypted) -> Sender<T, mtp::Encrypted> {
        Sender {
            stream: self.stream,
            addr: self.addr,
            state: self.state.into_encrypted(mtp),
            requests: self.requests,
            next_ping: Instant::now() + PING_DELAY,
            heard: true,
        }
    }
}

impl<T: Transport> Sender<T, mtp::Encrypted> {
    /// Стан сесії: ключ, сіль, різниця з часом сервера.
    pub fn mtp(&self) -> &mtp::Encrypted {
        &self.state.mtp
    }

    /// Прив'язує ключ цього з'єднання до постійного (<https://core.telegram.org/api/pfs>).
    /// Викликати до першого запиту. `false` — сервер відмовив.
    pub async fn bind(
        &mut self,
        permanent: &AuthKey,
        expires_at: i32,
    ) -> Result<bool, InvocationError> {
        self.bind_with(|state| state.buffer_bind(permanent, expires_at))
            .await
    }

    /// Те саме з прив'язкою, підписаною наперед.
    pub async fn send_binding(&mut self, binding: &Binding) -> Result<bool, InvocationError> {
        self.bind_with(|state| state.buffer_binding(binding)).await
    }

    async fn bind_with(
        &mut self,
        push: impl Fn(&mut connection::State<T, mtp::Encrypted>) -> Option<MsgId>,
    ) -> Result<bool, InvocationError> {
        if !self.requests.is_empty() {
            return Err(InvocationError::Dropped("binding goes before any request"));
        }
        let mut attempt = 0;
        loop {
            let Some(msg_id) = push(&mut self.state) else {
                return Err(InvocationError::Dropped("binding does not fit the session"));
            };
            let (result, rx) = oneshot::channel();
            self.requests.push(Request {
                body: Vec::new(),
                state: RequestState::Serialized(MsgIdPair::new(msg_id)),
                result,
            });
            match self.step_until_receive(rx).await {
                Ok(body) => return Ok(bool::from_bytes(&body)?),
                // Застаріла сіль: правильну сервер щойно надіслав.
                Err(InvocationError::Dropped(_)) if attempt == 0 => attempt += 1,
                Err(error) => return Err(error),
            }
        }
    }
}
