#!/usr/bin/env python3
"""Adds the Folia, Fabric and Pumpkin SMPs to a staged thin path test (stage.sh), and writes the bridge's saved
registry with all four SMPs into the Velocity instance. Usage: stage-platforms.py OUT_DIR"""
import hashlib, json, os, shutil, subprocess, sys, tarfile, zipfile

OUT = sys.argv[1]
STORE = os.path.join(OUT, "store")
HERE = os.path.dirname(os.path.abspath(__file__))
IDS = {"smp-folia": "6f2c1a90-0b0e-4a3c-9d63-2a7e8b1c0003", "smp-fabric": "6f2c1a90-0b0e-4a3c-9d63-2a7e8b1c0004", "smp-pumpkin": "6f2c1a90-0b0e-4a3c-9d63-2a7e8b1c0005"}
PORTS = {"smp-paper": 30000, "smp-folia": 30010, "smp-fabric": 30020, "smp-pumpkin": 30030}
PAPER_ID = "6f2c1a90-0b0e-4a3c-9d63-2a7e8b1c0001"
VELOCITY_ID = "6f2c1a90-0b0e-4a3c-9d63-2a7e8b1c0002"


def put(path, kind):
    sha = hashlib.sha256(open(path, "rb").read()).hexdigest()
    shutil.copy(path, os.path.join(STORE, sha))
    return {"sha256": sha, "size": os.path.getsize(path), "kind": kind}


def package(name):
    path = os.path.join(OUT, "work", name + ".zip")
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("gamemode.toml", f'name = "{name}"\npersistent = true\n')
        src = os.path.join(HERE, name)
        for root, _, files in os.walk(src):
            for f in files:
                full = os.path.join(root, f)
                z.write(full, os.path.relpath(full, src))
    return put(path, "zip")


lst = json.load(open(os.path.join(OUT, "list.json")))
java = lst["instances"][0]["java"]
flags = lst["instances"][0]["flags"]
folia_tgz = os.path.join(OUT, "work", "folia.tar.gz")
with tarfile.open(folia_tgz, "w:gz") as t:
    t.add("/root/test/prepared/folia", arcname=".")
files = [put(folia_tgz, "tar_gz"), put("/root/dl/fabric/fabric-server-26.3-0.20.1-1.1.2.jar", "file"),
         put("/root/dl/pumpkin/pumpkin-X64-Linux", "program"), put("/root/dl/plugins/FabricProxy-Lite-2.12.0.jar", "file"),
         put("/root/dl/plugins/fabric-api-0.170.0+26.3.jar", "file")]
folia, fabric, pumpkin, fpl, fapi = files
pkgs = {n: package(n) for n in IDS}
lst["files"] += files + list(pkgs.values())


def spec(name, platform, software, memory, heap, java_sha, extra_files=()):
    return {"id": IDS[name], "game_mode": name, "platform": platform, "persistent": True, "restart": 0, "memory_mb": memory, "heap_mb": heap,
            **({"java": java_sha} if java_sha else {}), "software": software, "layers": [], "package": pkgs[name]["sha256"],
            "files": list(extra_files), "render": [], "managed": ["mods/"] if extra_files else [], "values": {}, "flags": flags if java_sha else [],
            "start": [], "port": PORTS[name], "ports": [], "slots": 50, "forwarding_secret": "thin-path-secret", "start_timeout": 300}


lst["instances"] = [i for i in lst["instances"] if i["id"] not in IDS.values()]
lst["instances"] += [
    spec("smp-folia", "folia", folia["sha256"], 2560, 1536, java),
    spec("smp-fabric", "fabric", fabric["sha256"], 2560, 1536, java,
         [{"path": "mods/FabricProxy-Lite.jar", "sha256": fpl["sha256"]}, {"path": "mods/fabric-api.jar", "sha256": fapi["sha256"]}]),
    spec("smp-pumpkin", "pumpkin", pumpkin["sha256"], 1024, 0, None),
]
lst["version"] += 1
json.dump(lst, open(os.path.join(OUT, "list.json"), "w"), indent=1)

registry = {"version": 2, "settled": True, "lobby": "smp-paper",
            "modes": [{"name": n, "label": n.replace("smp-", "SMP on ").title(), "icon": "grass_block", "order": i, "closing": False, "players": 0}
                      for i, n in enumerate(PORTS)],
            "instances": [{"id": (PAPER_ID if n == "smp-paper" else IDS[n]), "game_mode": n, "address": f"127.0.0.1:{p}", "slots": 50, "bridge": False,
                           "state": "starting", "accepting": True, "closing": False, "players": 0} for n, p in PORTS.items()]}
reg = f"/opt/chunkfleet/persistent/{VELOCITY_ID}/plugins/bridge/registry.json"
json.dump(registry, open(reg, "w"), indent=1)
subprocess.run(["chown", "mc:mc", reg], check=True)
print("list version", lst["version"], "with", len(lst["instances"]), "instances")
