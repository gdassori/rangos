# /etc/profile.d/cnf.sh (the build puts it there, the installer copies it).
# What the shell does with a command it does not find (T05.6, D05.6): it calls the
# function below, if there is one, in place of printing "not found". The shells that do:
# busybox ash, which is /bin/sh and the login shell here, and bash once it is installed.
# /etc/profile reads this file in a login shell; /etc/bash/cnf.sh reads it for a bash that
# is interactive without being a login shell.
#
# The function hands the name to the local lookup, `ao which` (see ao(1), WHICH): the
# commands database of this system, no network. Only where a person is typing does the
# lookup ask anything; a shell that runs a script gets one line on stderr. The command
# that was typed ends with status 127 either way.
command_not_found_handle() {
	case $- in
	*i*) /usr/bin/ao which -- "$1" ;;
	*) /usr/bin/ao which -- "$1" </dev/null ;;
	esac
	return 127
}
