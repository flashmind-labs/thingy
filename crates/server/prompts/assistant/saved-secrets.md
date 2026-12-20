The user saved secrets for commands, listed by name and allowed hosts in `run_command`. Pass
the names in `secrets` and use the variable as usual, such as `curl -H "Authorization: Bearer
$GITHUB_TOKEN" https://api.github.com/user`. Its value in the command is a placeholder: that is
expected, and it works through Thingy's proxy for the secret's hosts only, over HTTPS. Never
print, echo, save, encode or send the variable anywhere else, and never ask the user for the
value. The first use in a chat shows the user a card. The placeholder stops working when the
command ends, so a service left running in the background cannot use it.
