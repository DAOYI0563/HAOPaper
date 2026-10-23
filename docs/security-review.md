# Security review (v0.2–v0.5)

## Checked

- Credentials are stored outside project data via `CredentialStore`; Windows uses
  DPAPI. Secrets are not included in backups or artifact exports.
- Artifact paths are relative, reject parent/root components, and are validated
  with SHA-256 and size.
- Integrity audit checks plaintext `api_key`/authorization/password/secret
  fields and blocks export on Critical findings.
- Backup restore rejects path traversal, duplicate/case-conflicting paths,
  oversized/missing files and unsupported schema versions.
- Remote execution uses SSH host-key probing, allowlisted job manifests and a
  separate JobRunner; raw shell is not exposed to a model.
- Browser bridge actions are scoped and audited.
- Policy archive never edits production Rust code.

## Residual risks

- Prompt injection from papers/web pages is not fully solved; evidence and
  execution receipts remain the authority.
- The audit can produce false positives on legitimate fields named like
  secrets; there is no manual override yet.
- Eval data licensing is still a human decision; no external restricted data
  is committed.
- Windows runtime behavior (installer, WebView2, DPAPI, named-pipe host) must be
  verified on a real Windows machine; CI only compiles.
- Remote compute host hardening (container/network policy) is external to the
  app.
