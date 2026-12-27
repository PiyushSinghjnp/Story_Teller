use crate::protocol::{response, wire};
use crate::*;
use futures_util::future::BoxFuture;
use tokio::sync::mpsc::Sender;
use tokio_tungstenite::tungstenite::Message;

type Found = Result<(Value, Value), String>;
pub struct Lookup {
    call: Value,
    stream: Option<Value>,
    work: BoxFuture<'static, Found>,
}
impl Lookup {
    pub fn start(call: &Value, app: &App, id: &str) -> Self {
        let request = call.clone();
        let state = app.clone();
        let reference = id.to_owned();
        Self {
            call: call.clone(),
            stream: None,
            work: Box::pin(async move {
                tokio::time::timeout(
                    Duration::from_secs(110),
                    delegate::run(&state, &request, &reference),
                )
                .await
                .unwrap_or_else(|_| {
                    Err(
                        "Task timed out. Check the NVIDIA model in Settings or try again later."
                            .into(),
                    )
                })
            }),
        }
    }
    // A side question belongs to an existing, parked streaming tool.
    // The internal NVIDIA request has no fabricated provider call ID.
    pub fn side_question(stream: &Value, request: &Value, app: &App, id: &str) -> Self {
        let mut job = Self::start(request, app, id);
        job.stream = Some(stream.clone());
        job
    }
    pub fn is_side_question(&self) -> bool {
        self.stream.is_some()
    }
    pub async fn poll(pending: &mut Option<Self>) -> Found {
        match pending {
            Some(job) => job.work.as_mut().await,
            None => std::future::pending().await,
        }
    }
    pub fn cancel(pending: &mut Option<Self>, tx: &Sender<Message>) -> anyhow::Result<()> {
        if let Some(job) = pending.take()
            && !job.is_side_question()
        {
            let mut answer = response(&job.call, json!({"cancelled":true}));
            answer["toolResponse"]["functionResponses"][0]["scheduling"] = json!("SILENT");
            tx.try_send(wire(answer))?;
        }
        Ok(())
    }
    pub fn cancelled_by(&self, ids: &[Value]) -> bool {
        ids.contains(&self.stream.as_ref().unwrap_or(&self.call)["id"])
    }
    pub fn answer(self, result: Value) -> Message {
        if let Some(stream) = self.stream {
            let mut reply = response(
                &stream,
                json!({"paused":true,"listenerQuestion":self.call["args"]["question"],"sideAnswer":result}),
            );
            let part = &mut reply["toolResponse"]["functionResponses"][0];
            part["willContinue"] = json!(true);
            part["scheduling"] = json!("INTERRUPT");
            wire(reply)
        } else {
            wire(response(&self.call, result))
        }
    }
}
