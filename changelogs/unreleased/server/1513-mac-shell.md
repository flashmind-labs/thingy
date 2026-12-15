### Added

- Server: the assistant runs shell commands on the user's Mac and reads their
  output, instead of typing them into Terminal. Commands run without asking,
  stop after 2 minutes unless the assistant asks for longer (at most 15), and
  are never offered in turns started by untrusted text or when the Mac is set
  to reading only.
