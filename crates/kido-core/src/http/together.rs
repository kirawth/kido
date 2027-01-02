//! Handlers often want to know the same thing at the same moment. One request is enough for all of them.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use bytes::Bytes;
use hyper::StatusCode;
use tokio::sync::watch;

use super::{DiscordError, HttpError};

/// An answer that several can have. Anything else that can go wrong is not the same for all.
pub(super) type Answer = Result<(StatusCode, Bytes), Box<DiscordError>>;

/// Questions that Discord has not answered yet, by path and query.
#[derive(Default)]
pub(super) struct Together(Mutex<Open>);

#[derive(Default)]
struct Open {
    questions: HashMap<String, watch::Receiver<Option<Answer>>>,
    /// Counts changes. Who asks after a change must not get an answer from before it.
    changes: u64,
}

impl Together {
    /// Something on Discord is different now.
    pub fn changed(&self) {
        let mut open = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        open.questions.clear();
        open.changes += 1;
    }

    /// Sends a request, or waits for the answer to the same one from somebody else.
    pub async fn ask(
        &self,
        question: String,
        send: impl Future<Output = Result<(StatusCode, Bytes), HttpError>>,
    ) -> Result<(StatusCode, Bytes), HttpError> {
        let (role, changes) = {
            let mut open = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let role = match open.questions.get(&question) {
                // Whoever asked may have stopped waiting without an answer.
                Some(answer) if answer.has_changed().is_ok() || answer.borrow().is_some() => Err(answer.clone()),
                _ => {
                    let (sender, answer) = watch::channel(None);
                    open.questions.insert(question.clone(), answer);
                    Ok(sender)
                }
            };
            (role, open.changes)
        };
        let sender = match role {
            Ok(sender) => sender,
            Err(mut answer) => {
                let answer = answer.wait_for(Option::is_some).await.ok().and_then(|answer| answer.clone());
                return match answer {
                    Some(answer) => answer.map_err(HttpError::from),
                    None => send.await,
                };
            }
        };
        let _asked = Asked { together: self, question, changes };
        let result = send.await;
        let answer = match &result {
            Ok(answer) => Some(Ok(answer.clone())),
            Err(HttpError::Discord(error)) => Some(Err(error.clone())),
            Err(_) => None,
        };
        sender.send_replace(answer);
        result
    }
}

/// Takes a question back when it is answered, or when nobody waits for the answer anymore.
struct Asked<'a> {
    together: &'a Together,
    question: String,
    changes: u64,
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        let mut open = self.together.0.lock().unwrap_or_else(PoisonError::into_inner);
        // After a change, it may already be somebody else's.
        if open.changes == self.changes {
            open.questions.remove(&self.question);
        }
    }
}
