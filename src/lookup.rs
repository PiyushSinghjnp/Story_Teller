use crate::protocol::{response, wire};
use crate::*;
use futures_util::future::BoxFuture;
use tokio::sync::mpsc::Sender;
use tokio_tungstenite::tungstenite::Message;

type Found = Result<(Value, Value), String>;
pub struct Lookup {
    call: Value,
    work: BoxFuture<'static, Found>,
}
impl Lookup {
    pub fn start(call: &Value, app: &App, id: &str) -> Self {
        let request = call.clone();
        let state = app.clone();
        let reference = id.to_owned();
        Self {
            call: call.clone(),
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
    pub async fn poll(pending: &mut Option<Self>) -> Found {
        match pending {
            Some(job) => job.work.as_mut().await,
            None => std::future::pending().await,
        }
    }
    pub fn cancel(pending: &mut Option<Self>, tx: &Sender<Message>) -> anyhow::Result<()> {
        if let Some(job) = pending.take() {
            let mut answer = response(&job.call, json!({"cancelled":true}));
            answer["toolResponse"]["functionResponses"][0]["scheduling"] = json!("SILENT");
            tx.try_send(wire(answer))?;
        }
        Ok(())
    }
    pub fn answer(self, result: Value) -> Message {
        wire(response(&self.call, result))
    }
}
