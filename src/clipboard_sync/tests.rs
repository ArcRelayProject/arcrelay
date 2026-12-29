use super::*;

#[test]
fn clipboard_welcome_accepts_current_and_legacy_selected_versions() {
    for version in 1..=arcrelay_protocol::clipboard_replication::VERSION {
        let features = [proto::FeatureVersion {
            feature: proto::Feature::ClipboardSync as i32,
            min_version: version,
            max_version: version,
        }];
        assert_eq!(negotiated_clipboard_version(&features), Ok(version));
    }
}

#[test]
fn clipboard_welcome_rejects_missing_unselected_and_unadvertised_versions() {
    let current = arcrelay_protocol::clipboard_replication::VERSION;
    assert!(negotiated_clipboard_version(&[]).is_err());
    for (feature, min_version, max_version) in [
        (proto::Feature::Clipboard, current, current),
        (proto::Feature::ClipboardSync, 0, 0),
        (proto::Feature::ClipboardSync, current + 1, current + 1),
        (proto::Feature::ClipboardSync, 1, current),
        (proto::Feature::ClipboardSync, current, 1),
    ] {
        assert!(negotiated_clipboard_version(&[proto::FeatureVersion {
            feature: feature as i32,
            min_version,
            max_version,
        }])
        .is_err());
    }
}

#[tokio::test]
async fn current_clipboard_handshake_keeps_connection_for_bidirectional_replication() {
    use arcrelay_core::domain::clipboard::ClipboardReplicaRecord;
    use arcrelay_core::infrastructure::clipboard_test_support::TestClipboardRepository;
    use arcrelay_protocol::clipboard_replication::{PeerClient, VERSION};

    tokio::time::timeout(Duration::from_secs(15), async {
        let root = tempfile::tempdir().unwrap();
        let left = test_network_runtime(&root.path().join("left"), "Left").await;
        let right = test_network_runtime(&root.path().join("right"), "Right").await;
        let mut incoming = right.subscribe();
        let pairing = left
            .connect(&test_advertisement(&right), SessionKind::Pairing)
            .await
            .unwrap();
        let responder = incoming.recv().await.unwrap();
        left.confirm_pairing_with_grants(
            &pairing,
            [GrantDirection::Inbound, GrantDirection::Outbound]
                .into_iter()
                .map(|direction| arcrelay_peer::Grant {
                    peer_id: right.device_id(),
                    capability: CapabilityId::ClipboardSync,
                    direction,
                    constraints: arcrelay_peer::GrantConstraints::None,
                    granted_at_ms: 1,
                })
                .collect(),
        )
        .await
        .unwrap();
        right.confirm_pairing(&responder).await.unwrap();
        pairing.close("paired");

        let local = TestClipboardRepository::open(None).await.unwrap().service();
        let remote = TestClipboardRepository::open(None).await.unwrap().service();
        let network = Arc::new(tokio::sync::OnceCell::new());
        assert!(network.set(left.clone()).is_ok());
        let (events, mut event_rx) = mpsc::channel(16);
        let manager = ClipboardSyncManager::new(
            local.clone(),
            network,
            Arc::new(ReverseFileProvider),
            root.path(),
            events,
        );
        let connection_manager = manager.clone();
        let peer = test_advertisement(&right);
        let _client = AbortTaskOnDrop(tokio::spawn(async move {
            connection_manager.run_connection(peer, false).await
        }));

        let session = incoming.recv().await.unwrap();
        let mut stream = session.accept_feature_stream().await.unwrap();
        assert_eq!(stream.feature_id, "arcrelay.control");
        let hello: proto::ClientControlFrame =
            read_message(&mut stream.receive, MAX_CONTROL_FRAME_SIZE)
                .await
                .unwrap();
        let Some(proto::client_control_frame::Body::Hello(hello)) = hello.body else {
            panic!("expected control hello");
        };
        let offered = hello
            .features
            .iter()
            .find(|f| f.feature == proto::Feature::ClipboardSync as i32)
            .unwrap();
        assert!(offered.min_version <= VERSION && offered.max_version == VERSION);
        write_message(
            &mut stream.send,
            &proto::ServerControlFrame {
                body: Some(proto::server_control_frame::Body::Welcome(
                    proto::ControlWelcome {
                        grants: vec![proto::GrantedCapability {
                            capability: CapabilityId::ClipboardSync.token().into(),
                            direction: proto::CapabilityDirection::Inbound as i32,
                            ..Default::default()
                        }],
                        features: vec![proto::FeatureVersion {
                            feature: proto::Feature::ClipboardSync as i32,
                            min_version: VERSION,
                            max_version: VERSION,
                        }],
                        ..Default::default()
                    },
                )),
            },
            MAX_CONTROL_FRAME_SIZE,
        )
        .await
        .unwrap();
        let _server = AbortTaskOnDrop(tokio::spawn(manager::serve_reverse_remote_file_streams(
            session.transport_handle(),
            Some(Arc::new(ReverseFileProvider)),
            RemoteFileAccess::from_grants(&[], GrantDirection::Inbound),
            Some(remote.clone()),
        )));

        assert!(
            matches!(
                event_rx.recv().await,
                Some(ServerEvent::DeviceConnected { .. })
            ),
            "the negotiated current version must reach the connected state"
        );
        let transport = manager
            .replica_connections
            .lock()
            .await
            .get(right.device_id().as_str())
            .cloned()
            .expect("the current protocol must use replica streams, not legacy subscriptions");
        let mut record = clipboard_version_record();
        record.sync_id = format!("{:064x}", 1);
        record.captured_at_ms = chrono::Utc::now().timestamp_millis();
        let row = ClipboardReplicaRecord {
            first_captured_at_ms: record.captured_at_ms,
            record,
            copy_count: 1,
            last_used_at_ms: None,
        };
        PeerClient::new(transport.clone())
            .send_record(row.clone(), true)
            .await
            .unwrap();
        assert_eq!(
            remote
                .replica_record(&row.record.sync_id)
                .await
                .unwrap()
                .unwrap()
                .record
                .text,
            row.record.text
        );
        let mut reverse = row;
        reverse.record.sync_id = format!("{:064x}", 2);
        reverse.record.text = Some("reverse replication".into());
        PeerClient::new(session.transport_handle())
            .send_record(reverse.clone(), true)
            .await
            .unwrap();
        assert_eq!(
            local
                .replica_record(&reverse.record.sync_id)
                .await
                .unwrap()
                .unwrap()
                .record
                .text,
            reverse.record.text
        );
        assert!(transport.close_reason().is_none());
        assert_eq!(
            manager.connected_peer_ids().await,
            vec![right.device_id().to_string()]
        );
        left.shutdown("test complete");
        right.shutdown("test complete");
    })
    .await
    .expect("current-version handshake and replication must complete");
}

#[tokio::test]
async fn startup_wait_retries_until_runtime_is_available() {
    let mut attempts = 0;
    let runtime = wait_for_available(Duration::from_millis(50), Duration::ZERO, || {
        attempts += 1;
        (attempts == 3).then_some("ready")
    })
    .await;

    assert_eq!(runtime, Some("ready"));
    assert_eq!(attempts, 3);
}

#[test]
fn automatic_discovery_never_initiates_first_pairing() {
    assert!(!should_start_connection(
        "desktop-a",
        "desktop-b",
        false,
        false,
        ConnectionIntent::Automatic,
    ));
    assert!(should_start_connection(
        "desktop-a",
        "desktop-b",
        false,
        false,
        ConnectionIntent::UserInitiated,
    ));
}

#[test]
fn paired_desktops_elect_one_automatic_dialer() {
    assert!(!should_start_connection(
        "desktop-z",
        "desktop-a",
        true,
        true,
        ConnectionIntent::Automatic,
    ));
    assert!(should_start_connection(
        "desktop-a",
        "desktop-z",
        true,
        true,
        ConnectionIntent::Automatic,
    ));
    assert!(!should_start_connection(
        "desktop-a",
        "desktop-a",
        true,
        true,
        ConnectionIntent::Automatic,
    ));
}

#[test]
fn paired_desktops_allow_the_other_side_to_recover_after_the_grace_period() {
    assert!(should_start_connection(
        "desktop-z",
        "desktop-a",
        true,
        true,
        ConnectionIntent::AutomaticFallback,
    ));
    assert!(should_start_connection(
        "desktop-a",
        "desktop-z",
        true,
        true,
        ConnectionIntent::AutomaticFallback,
    ));
    assert!(!should_start_connection(
        "desktop-a",
        "desktop-a",
        true,
        true,
        ConnectionIntent::AutomaticFallback,
    ));
    assert!(!should_start_connection(
        "desktop-z",
        "desktop-a",
        false,
        false,
        ConnectionIntent::AutomaticFallback,
    ));
}

#[test]
fn disabled_auto_connect_blocks_background_dials_but_not_manual_connection() {
    assert!(!should_start_connection(
        "desktop-a",
        "desktop-b",
        true,
        false,
        ConnectionIntent::Automatic,
    ));
    assert!(!should_start_connection(
        "desktop-a",
        "desktop-b",
        true,
        false,
        ConnectionIntent::AutomaticFallback,
    ));
    assert!(should_start_connection(
        "desktop-a",
        "desktop-b",
        true,
        false,
        ConnectionIntent::UserInitiated,
    ));
}

#[test]
fn only_desktop_platforms_host_the_desktop_control_service() {
    for platform in ["macos", "MAC", "darwin", "osx", "windows", "Win32", "linux"] {
        assert!(
            hosts_desktop_control_service(platform),
            "expected {platform} to be a desktop control host"
        );
    }
    for platform in ["ios", "iPadOS", "android", "", "unknown"] {
        assert!(
            !hosts_desktop_control_service(platform),
            "expected {platform} to be rejected as a desktop control host"
        );
    }
}

fn clipboard_version_record() -> ClipboardSyncRecord {
    ClipboardSyncRecord {
        sync_id: "sync-version".into(),
        kind: ClipboardContentKind::Text,
        text: Some("payload".into()),
        html: None,
        rtf: None,
        image_png: None,
        width: None,
        height: None,
        preview: "payload".into(),
        source_app: Some("Tests".into()),
        source_device_id: "source".into(),
        source_device_name: "Source".into(),
        captured_at_ms: 1,
        revision: 4,
        updated_by_device_id: "device-b".into(),
        favorite: true,
        favorite_revision: 2,
        favorite_updated_by_device_id: "device-b".into(),
        labels: vec![ClipboardLabel {
            id: "label-a".into(),
            name: "Label".into(),
            color: "#fff".into(),
            revision: 3,
            updated_by_device_id: "device-b".into(),
            deleted: false,
        }],
        label_memberships: vec![ClipboardLabelMembership {
            label_id: "label-a".into(),
            attached: true,
            revision: 5,
            updated_by_device_id: "device-b".into(),
        }],
        deleted: false,
        change_kind: ClipboardSyncChangeKind::Snapshot,
        live: false,
        text_syntax: ClipboardTextSyntax::Plain,
    }
}

#[test]
fn remote_clipboard_manifest_skips_records_already_covered() {
    let record = clipboard_version_record();
    let wire = wire_record(
        record.clone(),
        Some(proto::clipboard_sync_record::Payload::Text(
            "payload".into(),
        )),
    )
    .unwrap();
    let remote = RemoteClipboardVersion::from_wire(&wire);

    assert!(remote.has_current_content(&record));
    assert!(remote.covers(&record));

    let mut newer_membership = record;
    newer_membership.label_memberships[0].revision += 1;
    assert!(remote.has_current_content(&newer_membership));
    assert!(!remote.covers(&newer_membership));
}

async fn test_network_runtime(
    directory: &Path,
    name: &str,
) -> Arc<arcrelay_network::NetworkRuntime> {
    let repository: Arc<dyn arcrelay_peer::PeerRepository> =
        Arc::new(arcrelay_peer::InMemoryPeerRepository::default());
    let mut config = arcrelay_network::NetworkRuntimeConfig::new(
        directory.to_path_buf(),
        arcrelay_network::DeviceMetadata {
            name: name.into(),
            platform: "test".into(),
            model: "test".into(),
        },
        repository,
    );
    config.listen_address = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
    arcrelay_network::NetworkRuntime::bind(config)
        .await
        .unwrap()
}

fn test_advertisement(
    runtime: &arcrelay_network::NetworkRuntime,
) -> arcrelay_network::PeerAdvertisement {
    let address = std::net::SocketAddr::new(
        std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        runtime.local_port().unwrap(),
    );
    arcrelay_network::PeerAdvertisement {
        device_id: runtime.device_id(),
        public_key: runtime.public_key(),
        metadata: runtime.metadata(),
        addresses: vec![address.ip()],
        connection_addresses: vec![address],
        port: address.port(),
        certificate_sha256: runtime.certificate_sha256(),
        last_seen_at_ms: 1,
    }
}

struct ReverseFileProvider;

#[async_trait::async_trait]
impl RemoteFileProvider for ReverseFileProvider {
    async fn list_shares(
        &self,
    ) -> arcrelay_protocol::remote_files::RemoteFileResult<
        Vec<arcrelay_protocol::remote_files::RemoteFileShare>,
    > {
        Ok(vec![arcrelay_protocol::remote_files::RemoteFileShare {
            id: "left-share".into(),
            name: "Left Share".into(),
            writable: false,
        }])
    }

    async fn list_directory(
        &self,
        _: &str,
        _: &str,
        _: Option<&str>,
        _: u32,
        _: Option<&str>,
        _: arcrelay_protocol::remote_files::RemoteFileSortKey,
        _: arcrelay_protocol::remote_files::RemoteFileSortDirection,
    ) -> arcrelay_protocol::remote_files::RemoteFileResult<
        arcrelay_protocol::remote_files::RemoteFileDirectoryPage,
    > {
        Err(test_remote_file_error())
    }

    async fn create_directory(
        &self,
        _: &str,
        _: &str,
        _: &str,
    ) -> arcrelay_protocol::remote_files::RemoteFileResult<
        arcrelay_protocol::remote_files::RemoteFileEntry,
    > {
        Err(test_remote_file_error())
    }

    async fn rename(
        &self,
        _: &str,
        _: &str,
        _: &str,
    ) -> arcrelay_protocol::remote_files::RemoteFileResult<
        arcrelay_protocol::remote_files::RemoteFileEntry,
    > {
        Err(test_remote_file_error())
    }

    async fn delete(
        &self,
        _: &str,
        _: &str,
    ) -> arcrelay_protocol::remote_files::RemoteFileResult<()> {
        Err(test_remote_file_error())
    }

    async fn prepare_download(
        &self,
        _: &str,
        _: &str,
    ) -> arcrelay_protocol::remote_files::RemoteFileResult<
        arcrelay_protocol::remote_files::RemoteFileDownload,
    > {
        Err(test_remote_file_error())
    }

    async fn prepare_upload(
        &self,
        _: &str,
        _: &str,
        _: &str,
        _: u64,
        _: bool,
        _: Option<i64>,
    ) -> arcrelay_protocol::remote_files::RemoteFileResult<
        arcrelay_protocol::remote_files::RemoteFileUpload,
    > {
        Err(test_remote_file_error())
    }
}

fn test_remote_file_error() -> arcrelay_protocol::remote_files::RemoteFileError {
    arcrelay_protocol::remote_files::RemoteFileError::new(
        arcrelay_protocol::remote_files::RemoteFileErrorCode::Internal,
        "not used",
    )
}

#[tokio::test]
async fn responder_can_browse_initiator_files_over_the_same_control_connection() {
    let root = tempfile::tempdir().unwrap();
    let left = test_network_runtime(&root.path().join("left"), "Left").await;
    let right = test_network_runtime(&root.path().join("right"), "Right").await;
    let mut right_incoming = right.subscribe();

    let left_pairing = left
        .connect(&test_advertisement(&right), SessionKind::Pairing)
        .await
        .unwrap();
    let right_pairing = tokio::time::timeout(Duration::from_secs(2), right_incoming.recv())
        .await
        .unwrap()
        .unwrap();
    left.confirm_pairing(&left_pairing).await.unwrap();
    right.confirm_pairing(&right_pairing).await.unwrap();
    left_pairing.close("pairing complete");

    let left_control = left
        .connect(&test_advertisement(&right), SessionKind::Control)
        .await
        .unwrap();
    let right_control = tokio::time::timeout(Duration::from_secs(2), right_incoming.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(left_control.initiator_id(), &left.device_id());
    assert_eq!(right_control.initiator_id(), &left.device_id());

    let reverse_server = tokio::spawn(manager::serve_reverse_remote_file_streams(
        left_control.transport_handle(),
        Some(Arc::new(ReverseFileProvider)),
        RemoteFileAccess::from_grants(
            &[arcrelay_peer::Grant {
                peer_id: right.device_id(),
                capability: CapabilityId::RemoteFilesRead,
                direction: arcrelay_peer::GrantDirection::Inbound,
                constraints: arcrelay_peer::GrantConstraints::None,
                granted_at_ms: 1,
            }],
            arcrelay_peer::GrantDirection::Inbound,
        ),
        None,
    ));
    let registry = ConnectionRegistry::new();
    let negotiated_features = HashMap::from([(
        proto::Feature::RemoteFiles as i32,
        arcrelay_protocol::remote_files::REMOTE_FILE_PROTOCOL_VERSION,
    )]);
    let disconnect = registry
        .register_transport_with_features(
            left.device_id().as_str(),
            right_control.transport_handle(),
            negotiated_features,
        )
        .await;
    let connection = registry
        .transport_for_feature(
            left.device_id().as_str(),
            proto::Feature::RemoteFiles as i32,
            arcrelay_protocol::remote_files::REMOTE_FILE_PROTOCOL_VERSION,
        )
        .await
        .expect("responder should expose the authenticated transport");

    let response = tokio::time::timeout(
        Duration::from_secs(2),
        remote_file_request_on_connection(&connection, RemoteFileRequest::ListShares),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(response.shares.len(), 1);
    assert_eq!(response.shares[0].id, "left-share");

    registry
        .unregister(left.device_id().as_str(), &disconnect)
        .await;
    left_control.close("test complete");
    reverse_server.abort();
}

#[test]
fn clipboard_record_rejection_requires_explicit_invalid_argument_status() {
    assert!(!transfer::clipboard_record_rejected(None));
    for code in [
        proto::ErrorCode::Ok as i32,
        proto::ErrorCode::Internal as i32,
        999,
    ] {
        assert!(!transfer::clipboard_record_rejected(Some(&proto::Status {
            code,
            message: "invalid clipboard sync metadata".into(),
            ..Default::default()
        })));
    }
    assert!(transfer::clipboard_record_rejected(Some(&proto::Status {
        code: proto::ErrorCode::InvalidArgument as i32,
        message: "a different validation message".into(),
        ..Default::default()
    })));
}

#[tokio::test]
async fn rejected_clipboard_record_preserves_stream_for_next_record_and_ping() {
    tokio::time::timeout(Duration::from_secs(10), async {
        let root = tempfile::tempdir().unwrap();
        let left = test_network_runtime(&root.path().join("left"), "Left").await;
        let right = test_network_runtime(&root.path().join("right"), "Right").await;
        let mut inbound = right.subscribe();
        let outgoing = left
            .connect(&test_advertisement(&right), SessionKind::Pairing)
            .await
            .unwrap();
        let incoming = inbound.recv().await.unwrap();
        let connection = outgoing.transport_handle();
        let remote = incoming.transport_handle();
        let server = tokio::spawn(async move {
            let (mut send, mut recv) = remote.accept_bi().await.unwrap();
            for code in [proto::ErrorCode::InvalidArgument, proto::ErrorCode::Ok] {
                let frame: proto::ClientControlFrame =
                    read_message(&mut recv, MAX_CONTROL_FRAME_SIZE)
                        .await
                        .unwrap();
                let Some(proto::client_control_frame::Body::Request(request)) = frame.body else {
                    panic!("expected clipboard request")
                };
                let response = proto::ServerControlFrame {
                    body: Some(proto::server_control_frame::Body::Response(
                        proto::Response {
                            request_id: request.request_id,
                            status: Some(proto::Status {
                                code: code as i32,
                                message: "validation response".into(),
                                ..Default::default()
                            }),
                            ..Default::default()
                        },
                    )),
                };
                write_message(&mut send, &response, MAX_CONTROL_FRAME_SIZE)
                    .await
                    .unwrap();
            }
            let frame: proto::ClientControlFrame = read_message(&mut recv, MAX_CONTROL_FRAME_SIZE)
                .await
                .unwrap();
            assert!(matches!(
                frame.body,
                Some(proto::client_control_frame::Body::Ping(_))
            ));
            // Hold the stream open until the client confirms it remains usable.
            recv.read_u8().await.unwrap();
        });
        let (mut send, mut recv) = connection.open_bi().await.unwrap();
        let (tx, mut rx) = mpsc::channel(8);
        let reader = tokio::spawn(async move {
            while let Ok(frame) = recv_server_frame(&mut recv, Duration::from_secs(2)).await {
                if tx.send(frame).await.is_err() {
                    break;
                }
            }
        });
        let mut next_request_id = 1;
        let mut pending = VecDeque::new();
        let mut responses = HashMap::new();
        let mut sync = ClipboardDownloadSession {
            connection: &connection,
            send: &mut send,
            next_request_id: &mut next_request_id,
            pending: &mut pending,
            responses: &mut responses,
            incoming: &mut rx,
        };
        send_sync_record(&mut sync, clipboard_version_record(), true)
            .await
            .unwrap();
        send_sync_record(&mut sync, clipboard_version_record(), true)
            .await
            .unwrap();
        send_client_frame(
            &mut send,
            proto::ClientControlFrame {
                body: Some(proto::client_control_frame::Body::Ping(proto::Ping {
                    request_id: 3,
                    monotonic_elapsed_us: 0,
                })),
            },
        )
        .await
        .unwrap();
        assert!(connection.close_reason().is_none());
        send.write_u8(1).await.unwrap();
        server.await.unwrap();
        reader.abort();
        left.shutdown("test complete");
        right.shutdown("test complete");
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn manual_replication_uses_incoming_transport_and_reports_actual_changes() {
    use arcrelay_core::domain::clipboard::{ClipboardQuery, ClipboardReplicaRecord};
    use arcrelay_core::infrastructure::clipboard_test_support::TestClipboardRepository;
    let root = tempfile::tempdir().unwrap();
    let left = test_network_runtime(&root.path().join("left"), "Left").await;
    let right = test_network_runtime(&root.path().join("right"), "Right").await;
    let mut incoming = right.subscribe();
    let pair = left
        .connect(&test_advertisement(&right), SessionKind::Pairing)
        .await
        .unwrap();
    let responder = incoming.recv().await.unwrap();
    left.confirm_pairing(&pair).await.unwrap();
    right.confirm_pairing(&responder).await.unwrap();
    pair.close("paired");
    let outgoing = left
        .connect(&test_advertisement(&right), SessionKind::Control)
        .await
        .unwrap();
    let incoming = incoming.recv().await.unwrap();
    let a = TestClipboardRepository::open(None).await.unwrap().service();
    let b = TestClipboardRepository::open(None).await.unwrap().service();
    for service in [&a, &b] {
        let mut policy = service.policy().await.unwrap();
        policy.retention_days = 0;
        service.update_policy(policy).await.unwrap();
    }
    let row = ClipboardReplicaRecord {
        first_captured_at_ms: 1_700_000_000_000,
        copy_count: 3,
        last_used_at_ms: None,
        record: ClipboardSyncRecord {
            sync_id: format!("{:064x}", 1),
            kind: ClipboardContentKind::Text,
            text: Some("manual fixture".into()),
            html: None,
            rtf: None,
            image_png: None,
            width: None,
            height: None,
            preview: "manual fixture".into(),
            source_app: None,
            source_device_id: "a".into(),
            source_device_name: "A".into(),
            captured_at_ms: 1_700_000_000_100,
            revision: 3,
            updated_by_device_id: "a".into(),
            favorite: false,
            favorite_revision: 1,
            favorite_updated_by_device_id: "a".into(),
            labels: vec![],
            label_memberships: vec![],
            deleted: false,
            change_kind: ClipboardSyncChangeKind::Snapshot,
            live: false,
            text_syntax: Default::default(),
        },
    };
    a.apply_replica_record(row.clone()).await.unwrap();
    let access = || RemoteFileAccess::from_grants(&[], GrantDirection::Inbound);
    let _left_server = AbortTaskOnDrop(tokio::spawn(manager::serve_reverse_remote_file_streams(
        outgoing.transport_handle(),
        Some(Arc::new(ReverseFileProvider)),
        access(),
        Some(a.clone()),
    )));
    let _right_server = AbortTaskOnDrop(tokio::spawn(manager::serve_reverse_remote_file_streams(
        incoming.transport_handle(),
        Some(Arc::new(ReverseFileProvider)),
        access(),
        Some(b.clone()),
    )));
    let registry = ConnectionRegistry::new();
    let _disconnect = registry
        .register_transport_with_features(
            left.device_id().as_str(),
            incoming.transport_handle(),
            HashMap::from([(
                proto::Feature::ClipboardSync as i32,
                arcrelay_protocol::clipboard_replication::VERSION,
            )]),
        )
        .await;
    let (events, _rx) = mpsc::channel(16);
    let manager = ClipboardSyncManager::new(
        b.clone(),
        Arc::new(tokio::sync::OnceCell::new()),
        Arc::new(ReverseFileProvider),
        root.path(),
        events,
    );
    manager.attach_connection_registry(registry).await;
    assert!(
        manager.commands.lock().await.is_empty(),
        "there is deliberately no outgoing command route"
    );
    let result = manager.merge_all().await.unwrap();
    assert!(result.complete, "{result:?}");
    assert_eq!(result.devices, 1);
    assert_eq!(result.received, 1);
    assert_eq!(result.sent, 0);
    assert_eq!(result.total_records, 1);
    let result = manager.merge_all().await.unwrap();
    assert!(result.complete);
    assert_eq!(result.received + result.sent, 0);
    assert_eq!(result.total_records, 1);
    assert_eq!(
        b.history(ClipboardQuery::recent(1)).await.unwrap().entries[0].copy_count,
        3
    );
    let _busy = manager.manual_merge_gate.lock().await;
    assert!(manager
        .merge_all()
        .await
        .unwrap_err()
        .contains("already running"));
    drop(_busy);
    let mut offline_copy = row;
    offline_copy.record.sync_id = format!("{:064x}", 2);
    offline_copy.record.text = Some("copied before connection worker started".into());
    offline_copy.record.captured_at_ms += 1_000;
    offline_copy.record.live = true;
    offline_copy.record.change_kind = ClipboardSyncChangeKind::Copy;
    b.apply_replica_record(offline_copy.clone()).await.unwrap();
    let _worker = AbortTaskOnDrop(tokio::spawn(manager.replication_loop()));
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if a.replica_selection()
                .await
                .unwrap()
                .is_some_and(|selection| selection.sync_id == offline_copy.record.sync_id)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("a new worker must recover the durable copy without another notification");
    outgoing.close("test complete");
}

#[test]
fn standalone_desktops_request_only_their_feature_in_each_direction() {
    let clipboard = ControlProductScope::new(false, true, false);
    let input = ControlProductScope::new(false, false, true);
    for (scope, capability) in [
        (clipboard, CapabilityId::ClipboardSync),
        (input, CapabilityId::CrossScreenInject),
    ] {
        let grants = desktop_pairing_grants(scope);
        assert_eq!(grants.len(), 2);
        assert!(grants.iter().all(|grant| grant.capability == capability));
        assert_ne!(grants[0].direction, grants[1].direction);
        let Some(proto::client_control_frame::Body::Hello(hello)) = control_hello(scope).body
        else {
            panic!("expected control hello")
        };
        let has =
            |feature: proto::Feature| hello.features.iter().any(|f| f.feature == feature as i32);
        assert_eq!(has(proto::Feature::ClipboardSync), scope == clipboard);
        assert_eq!(has(proto::Feature::Blobs), scope == clipboard);
        assert!(!has(proto::Feature::RemoteFiles));
        assert!(!has(proto::Feature::InputReliable));
        assert_eq!(selected_clipboard_version(scope, &[]).unwrap(), None);
    }
    let invalid = [proto::FeatureVersion {
        feature: proto::Feature::ClipboardSync as i32,
        min_version: 1,
        max_version: u32::MAX,
    }];
    assert!(selected_clipboard_version(clipboard, &invalid).is_err());
    assert_eq!(selected_clipboard_version(input, &invalid).unwrap(), None);
    assert_eq!(
        desktop_pairing_grants(ControlProductScope::new(true, true, true)).len(),
        16
    );
}

#[tokio::test]
async fn control_handshake_without_clipboard_keeps_input_and_file_sessions_available() {
    for suite in [true, false] {
        tokio::time::timeout(Duration::from_secs(10), async {
            let root = tempfile::tempdir().unwrap();
            let left = test_network_runtime(&root.path().join("left"), "Left").await;
            let right = test_network_runtime(&root.path().join("right"), "Right").await;
            let mut incoming = right.subscribe();
            let peer = test_advertisement(&right);
            let pairing = left.connect(&peer, SessionKind::Pairing).await.unwrap();
            let responder = incoming.recv().await.unwrap();
            let capability = if suite {
                CapabilityId::RemoteFilesRead
            } else {
                CapabilityId::CrossScreenInject
            };
            let access = arcrelay_peer::Grant {
                peer_id: left.device_id(),
                capability,
                direction: GrantDirection::Inbound,
                constraints: arcrelay_peer::GrantConstraints::None,
                granted_at_ms: 1,
            };
            left.confirm_pairing_with_grants(
                &pairing,
                vec![arcrelay_peer::Grant {
                    peer_id: right.device_id(),
                    direction: GrantDirection::Outbound,
                    ..access.clone()
                }],
            )
            .await
            .unwrap();
            right
                .confirm_pairing_with_grants(&responder, vec![access.clone()])
                .await
                .unwrap();
            pairing.close("paired");
            let network = Arc::new(tokio::sync::OnceCell::new());
            assert!(network.set(left.clone()).is_ok());
            let (events, mut event_rx) = mpsc::channel(16);
            let mut manager = ClipboardSyncManager::new(
                Arc::new(ClipboardApplicationService::inactive()),
                network,
                Arc::new(ReverseFileProvider),
                root.path(),
                events,
            );
            Arc::get_mut(&mut manager).unwrap().scope =
                ControlProductScope::new(suite, false, true);
            let client = manager.clone();
            let _client = AbortTaskOnDrop(tokio::spawn(async move {
                client.run_connection(peer, false).await
            }));
            let session = incoming.recv().await.unwrap();
            let mut stream = session.accept_feature_stream().await.unwrap();
            let frame: proto::ClientControlFrame =
                read_message(&mut stream.receive, MAX_CONTROL_FRAME_SIZE)
                    .await
                    .unwrap();
            let Some(proto::client_control_frame::Body::Hello(hello)) = frame.body else {
                panic!("expected control hello")
            };
            let has =
                |kind: proto::Feature| hello.features.iter().any(|f| f.feature == kind as i32);
            assert!(!has(proto::Feature::ClipboardSync));
            assert_eq!(has(proto::Feature::RemoteFiles), suite);
            write_message(
                &mut stream.send,
                &proto::ServerControlFrame {
                    body: Some(proto::server_control_frame::Body::Welcome(
                        proto::ControlWelcome {
                            features: hello.features,
                            grants: vec![proto::GrantedCapability {
                                capability: capability.token().into(),
                                direction: proto::CapabilityDirection::Inbound as i32,
                                ..Default::default()
                            }],
                            ..Default::default()
                        },
                    )),
                },
                MAX_CONTROL_FRAME_SIZE,
            )
            .await
            .unwrap();
            assert!(matches!(
                event_rx.recv().await,
                Some(ServerEvent::DeviceConnected { .. })
            ));
            assert!(manager.replica_connections.lock().await.is_empty());
            let ping: proto::ClientControlFrame =
                read_message(&mut stream.receive, MAX_CONTROL_FRAME_SIZE)
                    .await
                    .unwrap();
            assert!(matches!(
                ping.body,
                Some(proto::client_control_frame::Body::Ping(_))
            ));
            if suite {
                let _server =
                    AbortTaskOnDrop(tokio::spawn(manager::serve_reverse_remote_file_streams(
                        session.transport_handle(),
                        Some(Arc::new(ReverseFileProvider)),
                        RemoteFileAccess::from_grants(&[access], GrantDirection::Inbound),
                        None,
                    )));
                let response = manager
                    .remote_file_request(right.device_id().as_str(), RemoteFileRequest::ListShares)
                    .await
                    .unwrap();
                assert_eq!(response.shares[0].id, "left-share");
            } else {
                assert!(manager.remote_file_devices().await.is_empty());
                assert!(manager
                    .remote_file_request(right.device_id().as_str(), RemoteFileRequest::ListShares)
                    .await
                    .is_err());
            }
            left.shutdown("test complete");
            right.shutdown("test complete");
        })
        .await
        .expect("control must connect even without a clipboard feature or repository");
    }
}
