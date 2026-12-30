use super::*;

pub(super) fn clipboard_message_frame(
    active_stage: &mut ActiveStage,
    message: ironrdp_cliprdr::backend::ClipboardMessage,
) -> SessionResult<Option<Vec<u8>>> {
    use ironrdp_cliprdr::backend::ClipboardMessage;

    let messages = match message {
        ClipboardMessage::SendInitiateCopy(formats) => {
            let Some(cliprdr) = active_stage.get_svc_processor_mut::<CliprdrClient>() else {
                return Ok(None);
            };
            cliprdr
                .initiate_copy(&formats)
                .map_err(|err| ironrdp_session::custom_err!("CLIPRDR", err))?
        }
        ClipboardMessage::SendFormatData(response) => {
            let Some(cliprdr) = active_stage.get_svc_processor_mut::<CliprdrClient>() else {
                return Ok(None);
            };
            cliprdr
                .submit_format_data(response)
                .map_err(|err| ironrdp_session::custom_err!("CLIPRDR", err))?
        }
        ClipboardMessage::SendInitiatePaste(format) => {
            let Some(cliprdr) = active_stage.get_svc_processor_mut::<CliprdrClient>() else {
                return Ok(None);
            };
            cliprdr
                .initiate_paste(format)
                .map_err(|err| ironrdp_session::custom_err!("CLIPRDR", err))?
        }
        ClipboardMessage::SendInitiateFileCopy(files) => {
            let Some(cliprdr) = active_stage.get_svc_processor_mut::<CliprdrClient>() else {
                return Ok(None);
            };
            cliprdr
                .initiate_file_copy(files)
                .map_err(|err| ironrdp_session::custom_err!("CLIPRDR", err))?
        }
        ClipboardMessage::SendFileContentsRequest(request) => {
            let Some(cliprdr) = active_stage.get_svc_processor_mut::<CliprdrClient>() else {
                return Ok(None);
            };
            cliprdr
                .request_file_contents(request)
                .map_err(|err| ironrdp_session::custom_err!("CLIPRDR", err))?
        }
        ClipboardMessage::SendFileContentsResponse(response) => {
            let Some(cliprdr) = active_stage.get_svc_processor_mut::<CliprdrClient>() else {
                return Ok(None);
            };
            cliprdr
                .submit_file_contents(response)
                .map_err(|err| ironrdp_session::custom_err!("CLIPRDR", err))?
        }
        ClipboardMessage::Error(_) => return Ok(None),
    };
    let frame = active_stage.process_svc_processor_messages(messages)?;
    if frame.is_empty() {
        Ok(None)
    } else {
        Ok(Some(frame))
    }
}

pub(super) fn drain_clipboard_outbox(
    active_stage: &mut ActiveStage,
    resources: &SessionResources,
) -> SessionResult<Vec<ActiveStageOutput>> {
    let messages: Vec<_> = {
        let mut outbox = resources
            .outbox
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        outbox.drain(..).collect()
    };
    let mut outputs = Vec::new();
    for message in messages {
        if let Some(frame) = clipboard_message_frame(active_stage, message)? {
            outputs.push(ActiveStageOutput::ResponseFrame(frame));
        }
    }
    Ok(outputs)
}

pub(super) fn clipboard_local_copy(
    active_stage: &mut ActiveStage,
    resources: &SessionResources,
) -> SessionResult<Vec<ActiveStageOutput>> {
    if !resources.clipboard.allowed() || resources.clipboard.local_text_snapshot().is_none() {
        return Ok(Vec::new());
    }
    let messages = {
        let Some(cliprdr) = active_stage.get_svc_processor_mut::<CliprdrClient>() else {
            return Ok(Vec::new());
        };
        cliprdr
            .initiate_copy(&[ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)])
            .map_err(|err| ironrdp_session::custom_err!("CLIPRDR", err))?
    };
    let frame = active_stage.process_svc_processor_messages(messages)?;
    if frame.is_empty() {
        Ok(Vec::new())
    } else {
        Ok(vec![ActiveStageOutput::ResponseFrame(frame)])
    }
}

pub(super) fn drive_clipboard_timeouts(active_stage: &mut ActiveStage) -> SessionResult<Vec<ActiveStageOutput>> {
    let messages = {
        let Some(cliprdr) = active_stage.get_svc_processor_mut::<CliprdrClient>() else {
            return Ok(Vec::new());
        };
        match cliprdr.drive_timeouts() {
            Ok(messages) => messages,
            Err(_) => return Ok(Vec::new()),
        }
    };
    let frame = active_stage.process_svc_processor_messages(messages)?;
    if frame.is_empty() {
        Ok(Vec::new())
    } else {
        Ok(vec![ActiveStageOutput::ResponseFrame(frame)])
    }
}
