# kalipso-cli's: the git branch after the directory in the prompt, for wherever the shell is.
# Sourced last, after the user's own startup files. Prompts that show git already, or no
# directory, are left as they are.

# x and Enter closes the terminal, unless x is something of yours already.
whence x >/dev/null || alias x=exit

# The prompt's directory, as zsh writes it (%~, %/, %d, %c, %C, %., %3~ or %(6~.…)), the styles
# right after it and the bracket that may close it.
_kalipso_dir='(%\([0-9]*~[^)]*\)|%-?[0-9]*[~/dcC.])((%[bBfuUsSkK]|%[FK]\{[^}]*\}|%\{[^%]*%\})*)(\]?)'

# Puts the branch in PROMPT after its directory, once. A prompt made again, as Kali's Ctrl+P
# makes it, gets it again before its next showing.
_kalipso_hook() {
  emulate -L zsh
  [[ $PROMPT == *_kalipso_b* || $PROMPT$RPROMPT == *(git|vcs_info|starship|p9k|gitstatus)* ]] &&
    return
  local head= rest=$PROMPT x
  local -i opened closed
  while [[ $rest =~ $_kalipso_dir ]]; do
    head+=${rest[1,MEND]}
    rest=${rest[MEND+1,-1]}
    # A directory inside %{…%} is in a literal escape, such as a window title.
    x=${head//\%\{/}
    opened=$(( (${#head} - ${#x}) / 2 ))
    x=${head//\%\}/}
    closed=$(( (${#head} - ${#x}) / 2 ))
    (( opened > closed )) && continue
    # After a bracket, as in Kali's -[~/dir], another one: -[branch].
    local sep=' '
    [[ -n $match[4] ]] && sep=-
    # The branch in the footer's magenta, then the color the prompt had back.
    local restore=%f scan=$head
    while [[ $scan =~ '%F\{[^}]*\}|%f' ]]; do
      restore=$MATCH
      scan=${scan[MEND+1,-1]}
    done
    PROMPT=$head'${_kalipso_b:+'$sep'[}%F{13}${_kalipso_b}'$restore'${_kalipso_b:+]}'$rest
    return
  done
}

_kalipso_branch() {
  # The branch, or the commit when there's none: symbolic-ref fails with 1 there, and with 128
  # outside a repository.
  local branch
  branch=$(command git --no-optional-locks symbolic-ref --short -q HEAD 2>/dev/null)
  (( $? == 1 )) && branch=$(command git --no-optional-locks rev-parse --short -q HEAD 2>/dev/null)
  _kalipso_b=${branch//\%/%%}
  _kalipso_hook
}

setopt prompt_subst
autoload -Uz add-zsh-hook && add-zsh-hook precmd _kalipso_branch
