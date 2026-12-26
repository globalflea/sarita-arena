// Copyright (c) 2026 the Sarita project authors

//! The gRPC service a [`Server`](crate::Server) serves: a new adapter value per `Session` call, `Describe` from the
//! description made at start (checking the token as `Hello` does).

use std::sync::Arc;

use tokio::sync::watch;
use tonic::{Request, Response, Status, Streaming};

use crate::adapter::Adapter;
use crate::outbox::SessionStream;
use crate::proto::adapter_server;
use crate::proto::{DescribeRequest, Description, FromArena};
use crate::session::{About, session};

/// The service of one server.
pub(crate) struct Service<F> {
    pub(crate) make: Arc<F>,
    pub(crate) about: About,
    pub(crate) description: Description,
    pub(crate) stop: watch::Receiver<bool>,
}

#[tonic::async_trait]
impl<F, A> adapter_server::Adapter for Service<F>
where
    F: Fn() -> A + Send + Sync + 'static,
    A: Adapter,
{
    type SessionStream = SessionStream;

    async fn session(
        &self,
        request: Request<Streaming<FromArena>>,
    ) -> Result<Response<SessionStream>, Status> {
        let adapter = (self.make)();
        let stream = session(
            adapter,
            self.about.clone(),
            request.into_inner(),
            self.stop.clone(),
        );
        Ok(Response::new(stream))
    }

    async fn describe(
        &self,
        request: Request<DescribeRequest>,
    ) -> Result<Response<Description>, Status> {
        match &self.about.token {
            Some(token) if *token != request.get_ref().token => {
                Err(Status::unauthenticated("wrong token"))
            }
            _ => Ok(Response::new(self.description.clone())),
        }
    }
}
