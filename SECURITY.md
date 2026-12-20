# Security Policy

## Reporting a vulnerability

Please report security problems privately to **security@grumptech.dev**. Do
not open a public issue for a vulnerability. Include what you found, how to
reproduce it, and which version it affects. You will get a reply as soon as
practical; this is a personal project, so there is no guaranteed response
time.

## Supported versions

There are no releases yet. Once there are, only the latest release receives
security fixes.

## Security model

fsdigest reads files and folders and computes hashes. It never writes to,
renames or deletes anything it hashes.

- **It follows symbolic links**, so a link inside a tree can make it read
  files outside that tree. It detects link loops and reports them rather than
  following them forever. Don't point it at a tree you don't trust to stay
  within bounds.
- **A digest is not a signature.** It shows that content matches, not who
  produced it. MD5 and SHA-1 are offered for compatibility with older
  tooling; both are broken for collision resistance, so don't use them where
  an attacker could craft colliding files.
- **Directory digests ignore names and folder structure.** Two trees with the
  same file contents in different folders or under different names produce
  the same digest. Don't use a directory digest to prove a layout is
  unchanged.
