"""Developer bootstrap; all credentials travel through stdin to Windows DPAPI.

Run with uv run --with pyyaml --with paramiko scripts/bootstrap-local.py ...
This script is not a product runtime dependency.
"""
import argparse
import json
import os
import subprocess
import uuid
from pathlib import Path

import paramiko
import yaml


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", required=True)
    parser.add_argument("--data-dir", required=True, help="Windows data directory")
    parser.add_argument("--model-url", required=True)
    parser.add_argument("--model-key-env", default="CPA_API_KEY")
    parser.add_argument("--models", required=True, help="Three comma-separated distinct model IDs")
    parser.add_argument("--mineru-config", type=Path, required=True)
    parser.add_argument("--ssh-alias", required=True)
    parser.add_argument("--remote-root", required=True)
    args = parser.parse_args()
    key = os.environ.get(args.model_key_env)
    if not key:
        raise SystemExit(f"Required environment variable is not set: {args.model_key_env}")
    models = [model.strip() for model in args.models.split(",") if model.strip()]
    if len(set(models)) < 3:
        raise SystemExit("Configure three distinct model IDs")
    mineru = yaml.safe_load(args.mineru_config.read_text())
    if not mineru.get("token"):
        raise SystemExit("MinerU token is not configured")
    ssh_config = paramiko.SSHConfig.from_path(str(Path.home() / ".ssh/config"))
    server = ssh_config.lookup(args.ssh_alias)
    if not server.get("identityfile"):
        raise SystemExit("Selected SSH alias has no IdentityFile")
    private_key = Path(server["identityfile"][0]).expanduser().read_text()
    port = int(server.get("port", 22))
    host = server["hostname"]
    host_lookup = host if port == 22 else f"[{host}]:{port}"
    known_hosts = paramiko.HostKeys(str(Path.home() / ".ssh/known_hosts"))
    known = known_hosts.lookup(host_lookup)
    host_key = None
    if known:
        # Pin the actual public key; do not infer trust from an SSH alias.
        preferred = next(iter(known.values()))
        host_key = f"{preferred.get_name()} {preferred.get_base64()}"
    prefix = "bootstrap-" + str(uuid.uuid4())
    provider_id = "cpa"
    secrets = {prefix + "-model": key, prefix + "-mineru": mineru["token"], prefix + "-ssh": private_key}
    provider = {
        "id": provider_id, "name": "CPA", "revision": 1, "enabled": True,
        "protocol": "openai_chat_completions", "base_url": args.model_url,
        "credential_ref": prefix + "-model",
        "models": [{"id": model, "identity": model, "capabilities": ["text"]} for model in models],
    }

    def route(model, stage=None, role=None):
        return {
            "id": str(uuid.uuid4()), "revision": 1, "project_id": None, "stage": stage,
            "role": role, "primary": {"provider_id": provider_id, "model": model},
            "required_capabilities": ["text"],
        }

    routes = [route(models[0])]
    routes += [route(model, "MODEL_DEBATE", role) for model, role in zip(models, ["proposer", "lead_skeptic", "judge"])]
    routes += [route(models[1], stage, "reviewer") for stage in ["THEORY_VERIFICATION", "SIMULATION_REVIEW", "FINAL_VALIDATION"]]
    target = {
        "id": "research-linux", "name": args.ssh_alias, "host": host, "port": port,
        "user": server["user"], "auth_method": "key", "credential_ref": prefix + "-ssh",
        "known_host_key": host_key, "work_directory": args.remote_root, "backend": "direct",
        "jump_target": None, "max_jobs": 2, "cpus_per_job": 2, "memory_mb": 4096,
        "gpu_devices": [], "runtime_profiles": [],
    }
    payload = {
        "settings": {
            "providers": [provider], "routes": routes,
            "services": [{"id": "mineru", "kind": "mineru", "name": "MinerU 精确解析",
                          "base_url": "https://mineru.net/api/v4", "credential_ref": prefix + "-mineru",
                          "enabled": True, "options": {"language": "en", "parse_mode": "compare"}}],
            "compute_targets": [target], "default_compute_target": target["id"],
        },
        "secrets": secrets,
    }
    result = subprocess.run(
        [args.exe, "--data-dir", args.data_dir, "--import-settings-stdin"],
        input=json.dumps(payload).encode("utf-8"), stdout=subprocess.PIPE, stderr=subprocess.PIPE,
    )
    # The application never echoes the imported payload.
    print(result.stdout.decode("utf-8", errors="replace").strip())
    if result.returncode:
        print(result.stderr.decode("utf-8", errors="replace").strip())
        raise SystemExit(result.returncode)


if __name__ == "__main__":
    main()
