"""A stand-in for the providers' HTTPS servers: a proxy that sends every connection, whatever its host, to one local HTTP server.

The compiled gateway runs unchanged against it: `variables` holds HTTPS_PROXY and the throwaway certificate authority it has to trust.
`hosts` lists every host a process tried to reach. Use it together with the `stub_llm` fixture:

    with HttpsFront(stub.port, ["api.kimi.com"], tmp_path) as front:
        ...  # start the core with front.variables in its environment
"""

from __future__ import annotations

import datetime
import ssl
import threading
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.x509.oid import NameOID

CA_NAME = "Twinlex test CA"


def _certificate(name: str, key: ec.EllipticCurvePrivateKey, signer: ec.EllipticCurvePrivateKey, extension, critical: bool) -> bytes:
    now = datetime.datetime.now(datetime.UTC)
    subject, issuer = (x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, n)]) for n in (name, CA_NAME))
    builder = x509.CertificateBuilder().subject_name(subject).issuer_name(issuer).public_key(key.public_key())
    builder = builder.serial_number(x509.random_serial_number()).add_extension(extension, critical)
    builder = builder.not_valid_before(now - datetime.timedelta(days=1)).not_valid_after(now + datetime.timedelta(days=1))
    return builder.sign(signer, hashes.SHA256()).public_bytes(serialization.Encoding.PEM)


def _certificates(hosts: list[str], folder: Path) -> tuple[Path, Path]:
    """Writes a new authority (`ca.pem`) and a certificate with its key for `hosts` (`leaf.pem`)."""
    ca_key, leaf_key = ec.generate_private_key(ec.SECP256R1()), ec.generate_private_key(ec.SECP256R1())
    ca, leaf = folder / "ca.pem", folder / "leaf.pem"
    ca.write_bytes(_certificate(CA_NAME, ca_key, ca_key, x509.BasicConstraints(True, None), True))
    names = x509.SubjectAlternativeName([x509.DNSName(host) for host in hosts])
    key_text = leaf_key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption())
    leaf.write_bytes(_certificate("twinlex-test", leaf_key, ca_key, names, False) + key_text)
    return ca, leaf


class HttpsFront:
    def __init__(self, port: int, hosts: list[str], folder: Path) -> None:
        ca, leaf = _certificates(hosts, folder)
        tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        tls.load_cert_chain(leaf)
        self.hosts: list[str] = []
        front = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, format, *args):
                pass

            def do_CONNECT(self):
                front.hosts.append(self.path.rsplit(":", 1)[0])
                self.connection.sendall(b"HTTP/1.1 200 OK\r\n\r\n")
                try:
                    self.connection = tls.wrap_socket(self.connection, server_side=True)
                except OSError:  # the client hung up, or does not trust the certificate
                    self.close_connection = True
                    return
                self.rfile, self.wfile = self.connection.makefile("rb"), self.connection.makefile("wb")
                self.handle_one_request()

            def _forward(self):
                body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
                dropped = ("host", "connection", "accept-encoding", "content-length")
                headers = {k: v for k, v in self.headers.items() if k.lower() not in dropped}
                server = HTTPConnection("127.0.0.1", port, timeout=60)
                server.request(self.command, self.path, body, headers)
                answer = server.getresponse()
                content = answer.read()
                server.close()
                self.send_response(answer.status)
                self.send_header("Content-Type", answer.headers.get("Content-Type", "application/json"))
                self.send_header("Content-Length", str(len(content)))
                self.send_header("Connection", "close")  # one request per connection
                self.end_headers()
                self.wfile.write(content)
                self.wfile.flush()

            do_GET = do_POST = _forward

        self._server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self._server.daemon_threads = True
        self.variables = {"HTTPS_PROXY": f"http://127.0.0.1:{self._server.server_address[1]}", "NODE_EXTRA_CA_CERTS": str(ca)}

    def __enter__(self) -> HttpsFront:
        threading.Thread(target=self._server.serve_forever, daemon=True).start()
        return self

    def __exit__(self, *_) -> None:
        self._server.shutdown()
        self._server.server_close()
