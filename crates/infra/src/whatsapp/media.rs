//! Pilih gambar dari pesan yang sedang ditangani tanpa menyimpan salinan antar-chat.

use base64::Engine;
use whatsapp_rust::prelude::*;

pub(super) fn quoted_message(message: &wa::Message) -> Option<&wa::Message> {
    message
        .context_info()?
        .quoted_message
        .as_option()
        .filter(|msg| !msg.is_view_once())
        .map(|msg| msg.get_base_message())
}

fn image_for_analysis(message: &wa::Message) -> Option<&wa::message::ImageMessage> {
    // Foto baru lebih diutamakan saat pengguna membalas foto lain.
    message
        .get_base_message()
        .image_message
        .as_option()
        .or_else(|| quoted_message(message)?.image_message.as_option())
}

pub(super) async fn download_base64(ctx: &MessageContext) -> anyhow::Result<String> {
    let image = image_for_analysis(&ctx.message)
        .ok_or_else(|| anyhow::anyhow!("pesan tidak mengandung gambar"))?;
    let bytes = ctx
        .client
        .download(image, Default::default())
        .await
        .map_err(|e| anyhow::anyhow!("gagal unduh gambar: {e}"))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vision_uses_quoted_photo_only_when_no_new_photo_is_attached() {
        let previous = proto!(wa::message::ImageMessage { caption: "lama" });
        let photo = proto!(wa::Message {
            image_message: MessageField::some(previous)
        });
        let context = proto!(wa::ContextInfo {
            quoted_message: MessageField::some(photo)
        });
        let question = wa::Message::text_with_context("Gambar apa?", context.clone());
        assert_eq!(
            image_for_analysis(&question).unwrap().caption.as_deref(),
            Some("lama")
        );

        let latest = proto!(wa::message::ImageMessage {
            caption: "baru",
            context_info: MessageField::some(context),
        });
        let question = proto!(wa::Message {
            image_message: MessageField::some(latest)
        });
        assert_eq!(
            image_for_analysis(&question).unwrap().caption.as_deref(),
            Some("baru")
        );
    }
}
