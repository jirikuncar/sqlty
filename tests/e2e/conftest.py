import os
import subprocess
import sys
from collections.abc import Callable
from pathlib import Path
from typing import Any

import pytest

pytestmark = pytest.mark.e2e


def _create_cli_runner(
    module_name: str, path_env_var: str = "PYTHONPATH"
) -> Callable[..., subprocess.CompletedProcess[str]]:
    src_dir = Path(__file__).parent.parent.parent / "src"

    def _run_cli(
        args: list[str | Path], kwargs: dict[str, Any] | None = None
    ) -> subprocess.CompletedProcess[str]:
        run_kwargs: dict[str, Any] = {
            "capture_output": True,
            "text": True,
        }

        if kwargs:
            run_kwargs.update(kwargs)

        str_args = [str(arg) for arg in args]

        env = run_kwargs.get("env", os.environ.copy())
        if not isinstance(env, dict):
            env = os.environ.copy()
        path_value = env.get(path_env_var, "")
        if path_value:
            env[path_env_var] = f"{src_dir}:{path_value}"
        else:
            env[path_env_var] = str(src_dir)

        run_kwargs["env"] = env

        return subprocess.run(
            [sys.executable, "-m", module_name] + str_args,
            **run_kwargs,
        )

    return _run_cli


@pytest.fixture
def cli() -> Callable[..., subprocess.CompletedProcess[str]]:
    return _create_cli_runner("sqlty")
