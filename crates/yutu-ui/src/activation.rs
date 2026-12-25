//! Listener for `yutu_core::activation`: a second launch of the app
//! asks this instance to show its main window (`Message::ShowMainWindow`).

use crate::Message;

/// Activation listener as an Iced subscription (Unix only).
#[cfg(unix)]
pub(crate) fn subscription() -> iced::Subscription<Message> {
    iced::Subscription::run(server::stream)
}

#[cfg(not(unix))]
pub(crate) fn subscription() -> iced::Subscription<Message> {
    iced::Subscription::none()
}

#[cfg(unix)]
mod server {
    use super::Message;
    use futures::channel::mpsc::Sender;
    use futures::SinkExt;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use yutu_core::activation as proto;

    pub(super) fn stream() -> impl futures::Stream<Item = Message> {
        iced::stream::channel(4, async move |out: Sender<Message>| {
            let path = proto::socket_path(&crate::data_dir());
            if let Err(e) = proto::prepare(&path) {
                yutu_core::app_log::warn("activation", format_args!("not listening: {e}"));
                return;
            }
            let listener = match tokio::net::UnixListener::bind(&path) {
                Ok(l) => l,
                Err(e) => {
                    yutu_core::app_log::warn(
                        "activation",
                        format_args!("bind {}: {e}", path.display()),
                    );
                    return;
                }
            };
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
            }
            loop {
                match listener.accept().await {
                    Ok((conn, _)) => {
                        tokio::spawn(serve(conn, out.clone()));
                    }
                    Err(e) => {
                        yutu_core::app_log::warn("activation", format_args!("accept: {e}"));
                        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    }
                }
            }
        })
    }

    async fn serve(conn: tokio::net::UnixStream, mut out: Sender<Message>) {
        let (r, mut w) = conn.into_split();
        let mut lines = BufReader::new(r).lines();
        let read = tokio::time::timeout(std::time::Duration::from_secs(2), lines.next_line());
        let Ok(Ok(Some(line))) = read.await else {
            return;
        };
        if line.trim() != proto::SHOW {
            return;
        }
        if out.send(Message::ShowMainWindow).await.is_ok() {
            let _ = w.write_all(format!("{}\n", proto::ACK).as_bytes()).await;
        }
    }
}
