use super::*;

#[allow(deprecated, reason = "Config still requires the legacy field alongside audio_playback_mode")]
fn build_connector(
    config: &RdpSessionConfig,
    desktop: (u16, u16),
    client_addr: SocketAddr,
    resources: &SessionResources,
) -> Result<ClientConnector, ConnectError> {
    let codecs = ironrdp_pdu::rdp::capability_sets::client_codecs_capabilities(&[])
        .map_err(|err| connect_err("bitmap codecs", err))?;
    let connector_config = ironrdp_connector::Config {
        credentials: config.credentials.to_connector(),
        domain: config.credentials.domain().map(str::to_string),
        enable_tls: true,
        enable_credssp: true,
        enable_standard_rdp_security: false,
        keyboard_type: KeyboardType::IBM_ENHANCED,
        keyboard_subtype: 0,
        keyboard_layout: 0,
        keyboard_functional_keys_count: 12,
        ime_file_name: String::new(),
        dig_product_id: String::new(),
        desktop_size: DesktopSize {
            width: desktop.0,
            height: desktop.1,
        },
        desktop_scale_factor: 0,
        desktop_physical_size: None,
        desktop_orientation: None,
        device_scale_factor: None,
        monitor_layout: None,
        monitor_extended_layout: None,
        relative_mouse_input: false,
        bitmap: Some(BitmapConfig {
            color_depth: 32,
            lossy_compression: true,
            codecs,
            drawing_orders: false,
        }),
        client_build: 0,
        client_name: "darky".to_string(),
        client_dir: String::new(),
        platform: MajorPlatformType::UNSPECIFIED,
        hardware_id: None,
        license_cache: None,
        enable_server_pointer: true,
        autologon: false,
        enable_audio_playback: false,
        enable_audio_capture: false,
        redirect_multiple_audio_devices: false,
        audio_playback_mode: Some(ironrdp_connector::AudioPlaybackMode::Disabled),
        request_data: None,
        pointer_software_rendering: false,
        multitransport_flags: None,
        compression_type: Some(CompressionType::K64),
        performance_flags: PerformanceFlags::default(),
        timezone_info: TimezoneInfo::default(),
        dynamic_time_zone: None,
        alternate_shell: String::new(),
        work_dir: String::new(),
        remote_application_mode: false,
        rail_support_level: ironrdp_pdu::rdp::capability_sets::RailSupportLevel::empty(),
        connection_type: ironrdp_pdu::gcc::ConnectionType::Lan,
        support_dyn_vc_gfx_protocol: false,
        rdp_version: ironrdp_pdu::gcc::RdpVersion::V5_PLUS,
    };

    let drdynvc = DrdynvcClient::new()
        .with_dynamic_channel(DisplayControlClient::new(|_| Ok(Vec::new())));
    let mut connector = ClientConnector::new(connector_config, client_addr).with_static_channel(drdynvc);
    if let Some(factory) = &resources.clipboard_factory {
        let backend = factory.build_cliprdr_backend();
        connector.attach_static_channel(Cliprdr::new(backend));
    }
    Ok(connector)
}

async fn verify_tofu(
    config: &RdpSessionConfig,
    tls_cert: &x509_cert::Certificate,
) -> Result<(), ConnectError> {
    let der = tls_cert
        .to_der()
        .map_err(|err| connect_err("encode server certificate", err))?;
    let presented = Fingerprint::from_der(&der);
    let store_path = config.tofu_path();
    let host = config.host.clone();
    let port = config.port;
    let prompter = config.tofu_prompt.clone();
    let fingerprint = presented.clone();

    let outcome = tokio::task::spawn_blocking(move || {
        let mut store = TofuStore::load(&store_path);
        let host_for_prompt = host.clone();
        verify_fingerprint(&mut store, &host, port, &fingerprint, |decision, presented| {
            let challenge = TofuChallenge {
                host: host_for_prompt.clone(),
                port,
                decision: decision.clone(),
                fingerprint: presented.clone(),
            };
            match &prompter {
                Some(prompt) => prompt(&challenge),
                None => false,
            }
        })
    })
    .await
    .map_err(|err| connect_err("RDP certificate verification task", err))?
    .map_err(|err| connect_err("verify RDP certificate", err))?;

    match outcome {
        VerificationOutcome::Trusted
        | VerificationOutcome::AcceptedNew
        | VerificationOutcome::AcceptedMismatch => Ok(()),
        VerificationOutcome::Rejected(decision) => {
            let detail = match decision {
                TofuDecision::Unknown => "unknown certificate rejected".to_string(),
                TofuDecision::Mismatch { expected, .. } => {
                    format!("certificate mismatch: expected {expected}, presented {presented}")
                }
                TofuDecision::Trusted => "certificate was rejected".to_string(),
            };
            Err(ConnectError(format!(
                "RDP certificate rejected for {}:{}: {detail}",
                config.host, config.port
            )))
        }
    }
}

async fn connect_and_finalize(
    config: &RdpSessionConfig,
    desktop: (u16, u16),
    resources: &SessionResources,
) -> Result<(ConnectionResult, UpgradedFramed), ConnectError> {
    let stream = tokio::time::timeout(
        CONNECT_TIMEOUT,
        TcpStream::connect((config.connect_host.as_str(), config.connect_port)),
    )
    .await
    .map_err(|_| ConnectError("RDP TCP connect timed out".to_string()))?
    .map_err(|err| connect_err("RDP TCP connect", err))?;
    let _ = stream.set_nodelay(true);
    let local_addr = stream
        .local_addr()
        .map_err(|err| connect_err("RDP local address", err))?;
    let mut framed = ironrdp_tokio::TokioFramed::new(stream);
    let mut connector = build_connector(config, desktop, local_addr, resources)?;

    let should_upgrade = tokio::time::timeout(
        CONNECT_TIMEOUT,
        connect_begin(&mut framed, &mut connector),
    )
    .await
    .map_err(|_| ConnectError("RDP negotiation timed out".to_string()))?
    .map_err(|err| connect_err("RDP negotiation", err))?;

    let (initial_stream, leftover_bytes) = framed.into_inner();
    let server_name = config.host.clone();
    let (tls_stream, tls_cert) = tokio::time::timeout(
        CONNECT_TIMEOUT,
        ironrdp_tls::upgrade(initial_stream, &server_name),
    )
    .await
    .map_err(|_| ConnectError("RDP TLS upgrade timed out".to_string()))?
    .map_err(|err| connect_err("RDP TLS upgrade", err))?;

    verify_tofu(config, &tls_cert).await?;

    let upgraded = ironrdp_tokio::mark_as_upgraded(should_upgrade, &mut connector);
    let erased_stream: Box<dyn AsyncReadWrite + Unpin + Send + Sync> = Box::new(tls_stream);
    let mut upgraded_framed =
        ironrdp_tokio::TokioFramed::new_with_leftover(erased_stream, leftover_bytes);
    let server_public_key = extract_tls_server_public_key(&tls_cert)
        .ok_or_else(|| ConnectError("unable to extract TLS server public key".to_string()))?
        .to_vec();

    let mut network_client = DarkyNetworkClient::new();
    let connection_outcome = tokio::time::timeout(
        CONNECT_TIMEOUT,
        connect_finalize(
            upgraded,
            connector,
            &mut upgraded_framed,
            &mut network_client,
            ServerName::from(config.host.as_str()),
            server_public_key,
            None,
        ),
    )
    .await
    .map_err(|_| ConnectError("RDP finalization timed out".to_string()))?
    .map_err(|err| connect_err("RDP finalization", err))?;
    let connection_result = connection_outcome
        .into_connected()
        .map_err(|err| connect_err("RDP finalization", err))?;

    Ok((connection_result, upgraded_framed))
}

pub(super) async fn run_connection(
    config: &RdpSessionConfig,
    desktop: (u16, u16),
    input_rx: &mut UnboundedReceiver<RdpInput>,
    resources: &SessionResources,
) -> Result<SessionFlow, ConnectError> {
    let (connection_result, framed) = connect_and_finalize(config, desktop, resources).await?;
    active_session(framed, connection_result, input_rx, resources, config)
        .await
        .map_err(|err| connect_err("RDP session", err))
}
