# Native Jelly

A native Jellyfin client for LG webOS televisions. This glossary names the concepts the code and
its documentation share, so a term means one thing wherever it appears.

## Servers and addresses

**Origin**:
One server's address as it is dialled: scheme, host and port.
_Avoid_: host, base URL, server address

**Mount**:
The path a server's API is served under, such as AIOStreams' `/jellyfin`; empty for a server at
the host root. Part of how a server is reached, not of how it is identified.
_Avoid_: subpath, prefix, base

**Mounted origin**:
An origin together with its mount — the form in which a server is signed in to, stored and
addressed.

**Folded origin**:
An origin read back from a complete URL, whose mount has become part of the request path. It
never carries a mount of its own.
_Avoid_: unmounted origin, bare origin

## Traffic

**Control plane**:
The traffic a client exchanges with a server's API: sign-in, browsing, playback negotiation and
artwork.

**Media plane**:
The traffic that carries the bytes of the file being played.
