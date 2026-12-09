import io
import re
import sys
import tokenize

READ = sys.version_info >= (3, 14)
PREFIX = re.compile(r"(?<![\w'\"])(?:[tT][rR]?|[rR][tT])['\"]")


def unreadable(source: str) -> bool:
    """Whether ``source`` has t-strings the running Python cannot read."""
    if READ:
        return False
    try:
        tokens = list(tokenize.generate_tokens(io.StringIO(source).readline))
    except (tokenize.TokenError, SyntaxError):
        return PREFIX.search(source) is not None
    return any(
        prefix.type == tokenize.NAME
        and prefix.string.lower() in {"t", "tr", "rt"}
        and string.type == tokenize.STRING
        and prefix.end == string.start
        for prefix, string in zip(tokens, tokens[1:], strict=False)
    )
