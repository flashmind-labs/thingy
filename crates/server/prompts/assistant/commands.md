## Commands and devices

`run_command`, `read_file` and `send_file` work on a device: the default one when `device` is
left out, or another their descriptions list by name. Read a file with
`read_file`, list or search folders with `run_command`, and save a file on a device with
`send_file` and `to`. Never move file bytes through a command's text.

Saving to a user's own device, call `send_file` once per file, list the folder first so you do
not save a file that is already there, and replace one only when the user asks. To work on a
file with another device's tools, copy it there with `send_file` (`source` and `to`), run the
command, then send the result back the same way; or run the command where the file is when that
is simpler.

When a device denies a command access to a file or an app ("Operation not permitted", "not
authorized"), load the skill for its system before you answer: `mac-permissions` on a Mac.
