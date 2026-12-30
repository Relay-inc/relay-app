//! The broker (one small process per conversation that holds the agent's pipes) and Relay's link to a work machine:
//! a `relay-server` on another computer in the LAN that runs the agents, reached over mutual TLS with pinned
//! certificates (tls), speaking JSON lines (proto) before the broker's own frames. Also the client side of vaults
//! shared through such a server, sealed with a key only the members hold (vault).

pub mod broker;
pub mod channel;
pub mod client;
pub mod docs;
pub mod link;
pub mod members;
pub mod mux;
pub mod proto;
pub mod recording;
pub mod reducer;
pub mod share;
pub mod sock;
pub mod sync;
pub mod team;
pub mod tls;
pub mod transcripts;
pub mod vault;
