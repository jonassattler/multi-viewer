//! Talks to large language models, and lets them use tools. Both kinds of API that other agents
//! connect to are spoken: that of OpenAI, which most servers have, local ones among them, and that of
//! Anthropic.
//!
//! [`Provider`] is a connection: which models there are ([`Provider::models`]), and one reply after
//! another, streamed. [`History`] is what was said, in the form its API has for it: nothing in it is
//! ever changed, as current models refuse a history that was. [`Agent`] is the loop around both: it
//! has the model answer, hands out the tools it calls, and goes on with what they returned.
//!
//! Nothing here blocks whoever calls it. The network is read on a thread of its own, and an
//! [`Agent`] is asked what is new with [`Agent::poll`].

mod agent;
#[cfg(feature = "fake")]
pub mod fake;
mod history;
mod provider;
mod sse;

pub use agent::{Agent, Event, Finish, Limits, State, SUMMARY_BEGINS};
pub use history::{History, Part, ToolResult, ToolSpec};
pub use provider::{
    Api, Call, Connection, Delta, Error, Model, Provider, Reply, Stop, Stopper, Usage,
};
