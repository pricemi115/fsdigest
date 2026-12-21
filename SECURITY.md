# Security Policy

## Reporting a vulnerability

Please report security problems privately to **security@grumptech.dev**. Do
not open a public issue for a vulnerability. Include what you found, how to
reproduce it, and which version it affects. You will get a reply as soon as
practical; this is a personal project, so there is no guaranteed response
time.

## Supported versions

Only the latest release receives security fixes.

## Security model

fsdigest reads files and folders and computes hashes. It never writes to,
renames or deletes anything it hashes.

- **It follows symbolic links**, so a link inside a tree can make it read
  files outside that tree. It detects link loops and reports them rather than
  following them forever. Don't point it at a tree you don't trust to stay
  within bounds.
- **A link to a folder is expanded every time it is reached**, as in the tool
  it replaces, so a few links can stand for billions of entries. The command
  line stops a build at five million files and folders (`--max-nodes`); the
  Rust library's limit is off unless the caller sets one
  (`Options::max_nodes`); the Node.js binding defaults to the same five
  million (`maxNodes`). Set a limit when scanning folders you do not trust. The limit bounds memory
  (about 150 bytes plus the path length per node) more tightly than time:
  each step costs more the deeper the folder sits, so a deep tree of links can
  take minutes to reach the limit.
- **Loop detection trusts folder inode numbers** (device and inode, or the
  real path where the system gives none). A file system that hands out
  non-unique folder inode numbers, as some network and FUSE mounts do, could
  make a folder look like its own ancestor and be cut short.
- **Names are untrusted text.** The default listing and error messages show
  control characters and text-direction overrides as escapes, and `jsonl`
  escapes the same characters, so a file name cannot drive your terminal.
  The `csv-legacy` format writes names as they are, as the tool it replaces
  does; use `jsonl` for untrusted trees. The Node.js binding returns names
  exactly as found, so a program that prints them must escape them itself.
- **Files can change while it runs.** A file replaced by a pipe between the
  moment it is listed and the moment it is read can make that open wait
  forever; the run is then stopped from outside. A file replaced by a device is
  refused once opened. Both need write access to the tree being scanned.
  In the Node.js binding the stuck open holds one thread of Node's pool, and a
  running call cannot be cancelled.
- **A digest is not a signature.** It shows that content matches, not who
  produced it. MD5 and SHA-1 are offered for compatibility with older
  tooling; both are broken for collision resistance, so don't use them where
  an attacker could craft colliding files.
- **Directory digests ignore names and folder structure.** Two trees with the
  same file contents in different folders or under different names produce
  the same digest. Don't use a directory digest to prove a layout is
  unchanged.
