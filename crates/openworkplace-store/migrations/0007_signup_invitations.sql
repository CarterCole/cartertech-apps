-- Invitations to sign up on the embedded hub (docs/design.md, "Who may sign up"). An
-- invitation belongs to the server, not to a tenant: whoever signs up has no account
-- yet. Only the SHA-256 of its code is kept, so reading this table invites nobody.
CREATE TABLE signup_invitation (
  code_hash  bytea PRIMARY KEY
               CONSTRAINT signup_invitation_hash_len CHECK (octet_length(code_hash) = 32),
  created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  expires_at timestamptz NOT NULL,
  used_at    timestamptz
);
