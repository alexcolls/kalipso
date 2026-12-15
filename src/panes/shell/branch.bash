# kalipso-cli's: the git branch after the directory in the prompt, for wherever the shell is. It
# runs from PROMPT_COMMAND before each prompt. Prompts that show git already, or no directory,
# are left as they are.
# x and Enter closes the terminal, unless x is something of yours already.
type x >/dev/null 2>&1 || alias x=exit
# The branch, or the commit when there's none: symbolic-ref fails with 1 there, and with 128
# outside a repository.
_kalipso_b=$(command git --no-optional-locks symbolic-ref --short -q HEAD 2>/dev/null)
(($? == 1)) && _kalipso_b=$(command git --no-optional-locks rev-parse --short -q HEAD 2>/dev/null)
case $PS1 in
*_kalipso_b* | *git* | *starship*) ;;
*)
  # The directory (\w or \W), the \[…\] styles right after it and the bracket that may close it.
  _kalipso_dir='\\[wW]((\\\[([^\\]|\\[^]])*\\\])*)(\]?)'
  _kalipso_esc='\\\[([^\\]|\\[^]])*\\\]'
  _kalipso_head= _kalipso_rest=$PS1
  while [[ $_kalipso_rest =~ $_kalipso_dir ]]; do
    _kalipso_x=${_kalipso_rest%%"${BASH_REMATCH[0]}"*}${BASH_REMATCH[0]}
    _kalipso_head+=$_kalipso_x
    _kalipso_rest=${_kalipso_rest:${#_kalipso_x}}
    _kalipso_close=${BASH_REMATCH[4]}
    # A directory inside \[…\] is in a literal escape, such as a window title.
    _kalipso_x=${_kalipso_head//'\['/}
    _kalipso_open=$(((${#_kalipso_head} - ${#_kalipso_x}) / 2))
    _kalipso_x=${_kalipso_head//'\]'/}
    (((${#_kalipso_head} - ${#_kalipso_x}) / 2 < _kalipso_open)) && continue
    # The branch in the footer's magenta, then the color the prompt had back.
    _kalipso_restore='\[\e[39m\]' _kalipso_x=$_kalipso_head
    while [[ $_kalipso_x =~ $_kalipso_esc ]]; do
      _kalipso_restore=${BASH_REMATCH[0]}
      _kalipso_x=${_kalipso_x#*"${BASH_REMATCH[0]}"}
    done
    # After a bracket, as in Kali's -[~/dir], another one: -[branch].
    [[ -n $_kalipso_close ]] && _kalipso_x=- || _kalipso_x=' '
    PS1=$_kalipso_head'${_kalipso_b:+'$_kalipso_x'[}\[\e[95m\]${_kalipso_b}'$_kalipso_restore'${_kalipso_b:+]}'$_kalipso_rest
    break
  done
  unset _kalipso_dir _kalipso_esc _kalipso_head _kalipso_rest _kalipso_x _kalipso_close _kalipso_open _kalipso_restore
  ;;
esac
