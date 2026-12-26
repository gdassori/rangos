# /etc/bash/cnf.sh (the build puts it there, the installer copies it).
# bash reads /etc/bash/*.sh in every interactive shell, login shell or not (its
# /etc/bash/bashrc does): the function for a command that is not found is the one of the
# login shells (T05.6).
if [ -r /etc/profile.d/cnf.sh ]; then . /etc/profile.d/cnf.sh; fi
