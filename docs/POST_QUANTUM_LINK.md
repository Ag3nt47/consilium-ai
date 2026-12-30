# Post-quantum link

Linked computers already seal and sign everything with a key from their pairing. That pairing uses
elliptic curves. Somebody who records it and the traffic today could open both with a large quantum
computer later. With **Post-quantum link** on (Settings, Connections) on both computers, each session
gets a second, fresh key that such a recording does not give away.

## How it works

- The two hellos of the ordinary handshake, already sealed, signed and bound to fresh nonces, carry
  one more field: an X25519 key and an ML-KEM-768 key from the dialler, and an X25519 key and an
  ML-KEM-768 ciphertext in the answer.
- HKDF-SHA256 makes one key for each direction from both secrets, salted with the pair key and bound
  to both names, both nonces and all public values.
- Every line of the session is then sealed again with ChaCha20-Poly1305 and a running number. A frame
  that is changed, repeated, left out, moved or unprotected ends the session.

No cryptography was written for this. ML-KEM (FIPS 203) is `libcrux-ml-kem`, whose code is formally
verified; its version is pinned. X25519 and HKDF are from `ring`.

## Older versions

A computer that does not know the field, or has the switch off, does not answer it. The session is
then the ordinary one, and the panel says "Ordinary" beside that computer. Nobody without the pair
key can take the field out to force that. Changing the switch renews the sessions at once.

## What it does not do

The pairing itself is still an elliptic curve exchange. Whoever breaks it one day could pose as one of
the computers from then on, but not read the protected sessions. An ordinary session, also one with an
older version, has no such protection. Short connections beside a session, such as a connection test
or a question about the other computer's status, are sealed with the pair key alone. The traffic to AI
providers, the phone page and the tunnel for split local models are not part of this either.

Code: `link_hybrid.rs`, `src/features/link-post-quantum`.
