//! Дзвінок: з типів `kg_ipc` у типи Dart.

use kg_ipc::{CallEnd, CallInfo, CallStage, Covered, Gear};

use crate::api::{self, CallEndWhy, CallStageKind, CoveredCall, GearState};

pub(crate) fn info(info: CallInfo) -> api::CallInfo {
    let (stage, end) = match info.stage {
        CallStage::Dialing => (CallStageKind::Dialing, None),
        CallStage::Ringing => (CallStageKind::Ringing, None),
        CallStage::Incoming => (CallStageKind::Incoming, None),
        CallStage::Connecting => (CallStageKind::Connecting, None),
        CallStage::Talking => (CallStageKind::Talking, None),
        CallStage::Reconnecting => (CallStageKind::Reconnecting, None),
        CallStage::Ended(why) => (CallStageKind::Ended, Some(end(why))),
    };
    api::CallInfo {
        chat: info.chat,
        name: info.name,
        outgoing: info.outgoing,
        video: info.video,
        stage,
        end,
        seconds: info.seconds,
        emoji: info.emoji,
        direct: info.direct,
        microphone: gear(info.microphone),
        camera: gear(info.camera),
        speaker: info.speaker,
        their_microphone: info.their_microphone,
        their_camera: info.their_camera,
    }
}

pub(crate) const fn covered(covered: Covered) -> CoveredCall {
    match covered {
        Covered::Nothing => CoveredCall::Nothing,
        Covered::Incoming => CoveredCall::Incoming,
        Covered::Going => CoveredCall::Going,
    }
}

const fn end(why: CallEnd) -> CallEndWhy {
    match why {
        CallEnd::HungUp => CallEndWhy::HungUp,
        CallEnd::Busy => CallEndWhy::Busy,
        CallEnd::Missed => CallEndWhy::Missed,
        CallEnd::Elsewhere => CallEndWhy::Elsewhere,
        CallEnd::Forbidden => CallEndWhy::Forbidden,
        CallEnd::Version => CallEndWhy::Version,
        CallEnd::Unsafe => CallEndWhy::Unsafe,
        CallEnd::Lost => CallEndWhy::Lost,
        CallEnd::Failed => CallEndWhy::Failed,
    }
}

const fn gear(gear: Gear) -> GearState {
    match gear {
        Gear::Off => GearState::Off,
        Gear::On => GearState::On,
        Gear::Broken => GearState::Broken,
    }
}
