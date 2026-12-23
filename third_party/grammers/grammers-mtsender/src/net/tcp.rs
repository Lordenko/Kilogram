// Copyright 2020 - developers of the `grammers` project.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
pub use tokio::net::tcp::{ReadHalf, WriteHalf};
use tracing::info;

use super::ServerAddr;
use super::tls::{self, Incoming, Outgoing};

pub enum NetStream {
    Tcp(TcpStream),
    Tls(TcpStream, Box<(Incoming, Outgoing)>),
}

pub enum Reader<'a> {
    Tcp(ReadHalf<'a>),
    Tls(tls::Reader<'a, ReadHalf<'a>>),
}

pub enum Writer<'a> {
    Tcp(WriteHalf<'a>),
    Tls(tls::Writer<'a, WriteHalf<'a>>),
}

impl AsyncRead for Reader<'_> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        into: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Tcp(half) => Pin::new(half).poll_read(cx, into),
            Self::Tls(half) => Pin::new(half).poll_read(cx, into),
        }
    }
}

impl AsyncWrite for Writer<'_> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Self::Tcp(half) => Pin::new(half).poll_write(cx, data),
            Self::Tls(half) => Pin::new(half).poll_write(cx, data),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Tcp(half) => Pin::new(half).poll_flush(cx),
            Self::Tls(half) => Pin::new(half).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Tcp(half) => Pin::new(half).poll_shutdown(cx),
            Self::Tls(half) => Pin::new(half).poll_shutdown(cx),
        }
    }
}

async fn open(address: &SocketAddr) -> io::Result<TcpStream> {
    let stream = TcpStream::connect(address).await?;
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

impl NetStream {
    pub(crate) fn split(&mut self) -> (Reader<'_>, Writer<'_>) {
        match self {
            Self::Tcp(stream) => {
                let (read, write) = stream.split();
                (Reader::Tcp(read), Writer::Tcp(write))
            }
            Self::Tls(stream, state) => {
                let (stream, sink) = stream.split();
                let (incoming, outgoing) = &mut **state;
                let state = incoming;
                let reader = tls::Reader { stream, state };
                let (stream, state) = (sink, outgoing);
                (
                    Reader::Tls(reader),
                    Writer::Tls(tls::Writer { stream, state }),
                )
            }
        }
    }

    pub(crate) async fn connect(addr: &ServerAddr) -> Result<Self, std::io::Error> {
        info!("connecting...");
        match addr {
            ServerAddr::Tcp { address } => Ok(NetStream::Tcp(open(address).await?)),
            ServerAddr::Tls {
                address,
                secret,
                domain,
                offset,
            } => {
                let mut stream = open(address).await?;
                tls::shake(&mut stream, secret, domain, *offset).await?;
                Ok(NetStream::Tls(stream, Box::default()))
            }
        }
    }

    pub(crate) async fn disconnect(&mut self) -> std::io::Result<()> {
        match self {
            Self::Tcp(stream) | Self::Tls(stream, _) => stream.shutdown().await,
        }
    }
}
