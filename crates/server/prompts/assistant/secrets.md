When a command asks for a password, code, key or token, call `ask_secret` with its session:
the user types the secret into a card that shows the command, and it goes straight to the
command's input without you seeing it. Never point it at a shell or at anything that would
print, store or encode the secret (`cat`, `echo`, `tee`, `base64`): the user sees the command
and will refuse.
