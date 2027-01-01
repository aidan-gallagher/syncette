# Completes the syncette command in bash. The package puts this where bash looks for it.
_syncette() {
	local word=${COMP_WORDS[COMP_CWORD]} command=${COMP_WORDS[1]} names=() name at
	COMPREPLY=()
	compopt +o default +o bashdefault 2>/dev/null

	if [[ $word == -* ]]; then
		local options="--json --help"
		((COMP_CWORD == 1)) && options+=" --version"
		[[ $command == create || $command == connect ]] && options+=" --name"
		mapfile -t COMPREPLY < <(compgen -W "$options" -- "$word")
		return
	fi

	# What was typed before this word, without the options.
	local before=()
	for ((at = 1; at < COMP_CWORD; at++)); do
		case ${COMP_WORDS[at]} in
		--name) ((++at == COMP_CWORD)) && return ;;
		-*) ;;
		*) before+=("${COMP_WORDS[at]}") ;;
		esac
	done
	command=${before[0]}

	case $command:${#before[@]} in
	:0)
		mapfile -t COMPREPLY < <(compgen -W "login status create invite connect disconnect delete" -- "$word")
		return
		;;
	create:1 | connect:1)
		compopt -o filenames 2>/dev/null
		mapfile -t COMPREPLY < <(compgen -A directory -- "$word")
		return
		;;
	invite:1 | disconnect:1 | delete:1) ;;
	disconnect:2)
		# As the command would get it, without quotes.
		name=${before[1]//\\/}
		name=${name#[\"\']}
		before[1]=${name%[\"\']}
		;;
	*) return ;;
	esac

	# The names on this computer come first, so a slow server only holds back its own.
	mapfile -t names < <(timeout 2 "${COMP_WORDS[0]/#\~/$HOME}" names "${before[@]}" 2>/dev/null)
	local quote=
	[[ $word == [\"\']* ]] && quote=${word:0:1}
	word=${word#"$quote"}
	[[ $quote ]] || word=${word//\\/}
	for name in "${names[@]}"; do
		[[ $name && $name == "$word"* ]] || continue
		# Inside quotes, a name needs nothing more.
		[[ $quote ]] || printf -v name %q "$name"
		COMPREPLY+=("$name")
	done
}
complete -F _syncette syncette
