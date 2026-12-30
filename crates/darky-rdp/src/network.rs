//! Custom IronRDP network client for Kerberos KDC transport.
//!
//! Only raw TCP and UDP KDC transport are supported; HTTP/HTTPS KDC proxies
//! are rejected so `darky-rdp` does not pull in an HTTP/TLS client stack.

use std::time::Duration;

use ironrdp_connector::sspi::generator::NetworkRequest;
use ironrdp_connector::sspi::network_client::NetworkProtocol;
use ironrdp_connector::{ConnectorError, ConnectorErrorExt as _};
use ironrdp_async::NetworkClient;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpStream, UdpSocket};

const KDC_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const KDC_READ_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_KDC_RESPONSE: usize = 4 * 1024 * 1024;
const UDP_RESPONSE_BUFFER: usize = 0xbb80;

/// Darky's minimal async network client for CredSSP/Kerberos KDC requests.
#[derive(Clone, Copy, Debug, Default)]
pub struct DarkyNetworkClient;

impl DarkyNetworkClient {
    pub fn new() -> Self {
        Self
    }
}

fn unsupported_protocol() -> ConnectorError {
    ConnectorError::reason(
        "KDC transport",
        "HTTP/HTTPS KDC proxy transport is not supported by Darky",
    )
}

fn host_and_port(request: &NetworkRequest, default_port: u16) -> (String, u16) {
    let host = request.url.host_str().unwrap_or_default().to_string();
    let port = request.url.port().unwrap_or(default_port);
    (host, port)
}

async fn send_tcp(request: &NetworkRequest) -> Result<Vec<u8>, ConnectorError> {
    let (host, port) = host_and_port(request, 88);
    if host.is_empty() {
        return Err(ConnectorError::reason("KDC transport", "missing KDC host"));
    }
    let stream = tokio::time::timeout(KDC_CONNECT_TIMEOUT, TcpStream::connect((host.as_str(), port)))
        .await
        .map_err(|_| ConnectorError::reason("KDC TCP connect", "connection timed out"))?
        .map_err(|err| ConnectorError::reason("KDC TCP connect", err.to_string()))?;
    let _ = stream.set_nodelay(true);
    let mut stream = stream;
    stream
        .write_all(&request.data)
        .await
        .map_err(|err| ConnectorError::reason("KDC TCP write", err.to_string()))?;
    stream
        .flush()
        .await
        .map_err(|err| ConnectorError::reason("KDC TCP flush", err.to_string()))?;

    let mut len_buf = [0u8; 4];
    tokio::time::timeout(KDC_READ_TIMEOUT, stream.read_exact(&mut len_buf))
        .await
        .map_err(|_| ConnectorError::reason("KDC TCP read", "read timed out"))?
        .map_err(|err| ConnectorError::reason("KDC TCP read", err.to_string()))?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > MAX_KDC_RESPONSE {
        return Err(ConnectorError::reason(
            "KDC TCP read",
            "response exceeds maximum allowed size",
        ));
    }
    let mut response = vec![0u8; len + 4];
    response[0..4].copy_from_slice(&len_buf);
    tokio::time::timeout(KDC_READ_TIMEOUT, stream.read_exact(&mut response[4..]))
        .await
        .map_err(|_| ConnectorError::reason("KDC TCP read", "read timed out"))?
        .map_err(|err| ConnectorError::reason("KDC TCP read", err.to_string()))?;
    Ok(response)
}

fn udp_bind_addr_for(target: std::net::SocketAddr) -> &'static str {
    match target {
        std::net::SocketAddr::V6(_) => "[::]:0",
        std::net::SocketAddr::V4(_) => "0.0.0.0:0",
    }
}

async fn send_udp_to(
    request: &NetworkRequest,
    target: std::net::SocketAddr,
) -> Result<Vec<u8>, ConnectorError> {
    let socket = UdpSocket::bind(udp_bind_addr_for(target))
        .await
        .map_err(|err| ConnectorError::reason("KDC UDP bind", err.to_string()))?;
    socket
        .send_to(&request.data, target)
        .await
        .map_err(|err| ConnectorError::reason("KDC UDP send", err.to_string()))?;
    let mut buf = vec![0u8; UDP_RESPONSE_BUFFER];
    let received = tokio::time::timeout(KDC_READ_TIMEOUT, socket.recv(&mut buf))
        .await
        .map_err(|_| ConnectorError::reason("KDC UDP receive", "receive timed out"))?
        .map_err(|err| ConnectorError::reason("KDC UDP receive", err.to_string()))?;
    let len = u32::try_from(received)
        .map_err(|_| ConnectorError::reason("KDC UDP receive", "response too large"))?;
    let mut reply = Vec::with_capacity(received + 4);
    reply.extend_from_slice(&len.to_be_bytes());
    reply.extend_from_slice(&buf[..received]);
    Ok(reply)
}

async fn send_udp(request: &NetworkRequest) -> Result<Vec<u8>, ConnectorError> {
    let (host, port) = host_and_port(request, 88);
    if host.is_empty() {
        return Err(ConnectorError::reason("KDC transport", "missing KDC host"));
    }
    let resolved = tokio::time::timeout(
        KDC_CONNECT_TIMEOUT,
        tokio::net::lookup_host((host.as_str(), port)),
    )
    .await
    .map_err(|_| ConnectorError::reason("KDC UDP resolve", "resolution timed out"))?
    .map_err(|err| ConnectorError::reason("KDC UDP resolve", err.to_string()))?;
    let targets: Vec<std::net::SocketAddr> = resolved.collect();
    if targets.is_empty() {
        return Err(ConnectorError::reason(
            "KDC UDP resolve",
            "host resolved to no addresses",
        ));
    }
    let mut last_error = None;
    for target in targets {
        match send_udp_to(request, target).await {
            Ok(reply) => return Ok(reply),
            Err(err) => last_error = Some(err),
        }
    }
    Err(last_error.unwrap_or_else(|| {
        ConnectorError::reason("KDC UDP resolve", "host resolved to no addresses")
    }))
}

impl NetworkClient for DarkyNetworkClient {
    async fn send(&mut self, request: &NetworkRequest) -> Result<Vec<u8>, ConnectorError> {
        match request.protocol {
            NetworkProtocol::Tcp => send_tcp(request).await,
            NetworkProtocol::Udp => send_udp(request).await,
            NetworkProtocol::Http | NetworkProtocol::Https => Err(unsupported_protocol()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ironrdp_connector::sspi::generator::NetworkRequest;
    use ironrdp_connector::sspi::network_client::NetworkProtocol;

    fn block_on<F: core::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(future)
    }

    fn request(protocol: NetworkProtocol, url: &str) -> NetworkRequest {
        NetworkRequest {
            protocol,
            url: url.parse().expect("url"),
            data: b"kdc-request".to_vec(),
        }
    }

    #[test]
    fn http_and_https_kdc_transport_are_rejected() {
        let mut client = DarkyNetworkClient::new();
        let err = block_on(client.send(&request(
            NetworkProtocol::Http,
            "http://127.0.0.1:8080/kdc",
        )))
        .expect_err("HTTP must be rejected");
        assert!(
            err.to_string().contains("HTTP") || format!("{err:?}").contains("HTTP"),
            "unexpected error: {err}"
        );
        let err = block_on(client.send(&request(
            NetworkProtocol::Https,
            "https://127.0.0.1:8443/kdc",
        )))
        .expect_err("HTTPS must be rejected");
        assert!(
            err.to_string().contains("HTTP") || format!("{err:?}").contains("HTTP"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn tcp_kdc_transport_prefixes_big_endian_length() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let handle = std::thread::spawn(move || {
            use std::io::{Read, Write};
            let (mut stream, _) = listener.accept().expect("accept");
            let mut request = [0u8; 11];
            stream.read_exact(&mut request).expect("read request");
            assert_eq!(&request, b"kdc-request");
            let payload = b"kdc-reply";
            stream
                .write_all(&(payload.len() as u32).to_be_bytes())
                .expect("write len");
            stream.write_all(payload).expect("write payload");
        });
        let mut client = DarkyNetworkClient::new();
        let response = block_on(client.send(&request(
            NetworkProtocol::Tcp,
            &format!("tcp://{addr}/kdc"),
        )))
        .expect("tcp response");
        handle.join().expect("server thread");
        assert_eq!(&response[0..4], &9u32.to_be_bytes());
        assert_eq!(&response[4..], b"kdc-reply");
    }

    #[test]
    fn udp_bind_addr_matches_destination_family() {
        let v4: std::net::SocketAddr = "127.0.0.1:88".parse().unwrap();
        let v6: std::net::SocketAddr = "[::1]:88".parse().unwrap();
        assert_eq!(udp_bind_addr_for(v4), "0.0.0.0:0");
        assert_eq!(udp_bind_addr_for(v6), "[::]:0");
        assert_ne!(udp_bind_addr_for(v4), "127.0.0.1:0");
        assert_ne!(udp_bind_addr_for(v6), "127.0.0.1:0");
    }

    #[test]
    fn udp_kdc_transport_prefixes_response_length() {
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").expect("bind");
        let addr = socket.local_addr().expect("addr");
        let handle = std::thread::spawn(move || {
            let mut buf = [0u8; 64];
            let (n, peer) = socket.recv_from(&mut buf).expect("recv");
            assert_eq!(&buf[..n], b"kdc-request");
            socket.send_to(b"udp-reply", peer).expect("send");
        });
        let mut client = DarkyNetworkClient::new();
        let response = block_on(client.send(&request(
            NetworkProtocol::Udp,
            &format!("udp://{addr}/kdc"),
        )))
        .expect("udp response");
        handle.join().expect("server thread");
        assert_eq!(&response[0..4], &9u32.to_be_bytes());
        assert_eq!(&response[4..], b"udp-reply");
    }
}
