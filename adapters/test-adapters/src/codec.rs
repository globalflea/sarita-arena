// Copyright (c) 2026 the Sarita project authors

//! The test adapters' gRPC codec: prost's, except that a [`FromAdapter`] marked as [`GARBAGE`] is written as bytes
//! that are not protobuf (for the misbehaving adapter). An adapter library would use `tonic_prost::ProstCodec`.

use std::any::Any;
use std::marker::PhantomData;

use prost::Message;
use prost::bytes::BufMut;
use tonic::Status;
use tonic::codec::{BufferSettings, Codec, EncodeBuf, Encoder};
use tonic_prost::ProstDecoder;

use crate::proto::{FromAdapter, from_adapter};

/// The `Log` line that marks a message to be written as garbage.
pub const GARBAGE: &str = "\u{0}garbage\u{0}";

/// Bytes that no protobuf decoder accepts: a field with wire type 7 and a truncated varint.
const NOT_PROTOBUF: [u8; 6] = [0x0f, 0xff, 0xff, 0xff, 0xff, 0xff];

/// prost's codec with the garbage escape hatch.
#[derive(Debug, Clone)]
pub struct AdapterCodec<T, U>(PhantomData<(T, U)>);

impl<T, U> Default for AdapterCodec<T, U> {
    fn default() -> Self {
        AdapterCodec(PhantomData)
    }
}

impl<T, U> Codec for AdapterCodec<T, U>
where
    T: Message + Send + 'static,
    U: Message + Default + Send + 'static,
{
    type Encode = T;
    type Decode = U;
    type Encoder = GarbageEncoder<T>;
    type Decoder = ProstDecoder<U>;

    fn encoder(&mut self) -> Self::Encoder {
        GarbageEncoder(PhantomData)
    }

    fn decoder(&mut self) -> Self::Decoder {
        ProstDecoder::new(BufferSettings::default())
    }
}

/// prost's encoder, except for [`GARBAGE`].
#[derive(Debug)]
pub struct GarbageEncoder<T>(PhantomData<T>);

impl<T: Message + 'static> Encoder for GarbageEncoder<T> {
    type Item = T;
    type Error = Status;

    fn encode(&mut self, item: T, dst: &mut EncodeBuf<'_>) -> Result<(), Status> {
        if is_garbage(&item) {
            dst.put_slice(&NOT_PROTOBUF);
            return Ok(());
        }
        item.encode(dst)
            .map_err(|e| Status::internal(e.to_string()))
    }

    fn buffer_settings(&self) -> BufferSettings {
        BufferSettings::default()
    }
}

fn is_garbage(item: &dyn Any) -> bool {
    match item.downcast_ref::<FromAdapter>() {
        Some(message) => {
            matches!(&message.message, Some(from_adapter::Message::Log(log)) if log.line == GARBAGE)
        }
        None => false,
    }
}
