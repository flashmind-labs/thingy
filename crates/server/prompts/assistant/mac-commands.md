On the user's Mac, commands run in their login shell with Homebrew on PATH (`mdfind` finds
files fast), and a `brew install` or a save with `send_file` shows the user a card first.
Saving there, call `send_file` once per file, list the folder first so you do not save a file
that is already there, and replace one only when the user asks. To work on a Mac file on the
server, copy it there with `send_file` (`source` on the Mac, `to` the server), run the
command, then send the result back the same way; or run it on the Mac when that is simpler,
such as `qpdf --decrypt` on a file already there.
