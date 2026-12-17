//! Writes one tree's meshes as text, for looking at it.
//!
//! `cargo run --release -p contour-world --example tree_dump -- <kind> <shape> <near|far> <height> <out.txt>`
//!
//! `kind` is conifer, broadleaf, young, fruit or bush. The file has one
//! `m <material>` line per mesh, then `v x y z nx ny nz r g b u v` lines and
//! `f a b c` lines (indices within that mesh). `scripts/render_tree.py`
//! draws it.

use std::io::Write;

use contour_world::{ForestKind, ForestMaterial, Instance, Lod, tree_meshes};

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 5 {
        eprintln!("usage: tree_dump <kind> <shape> <near|far> <height> <out.txt> [x z]");
        std::process::exit(2);
    }
    let kind = match args[0].as_str() {
        "conifer" => ForestKind::Conifer,
        "broadleaf" => ForestKind::Broadleaf,
        "young" => ForestKind::YoungTree,
        "fruit" => ForestKind::FruitTree,
        "bush" => ForestKind::Undergrowth,
        other => panic!("unknown kind {other}"),
    };
    let shape: usize = args[1].parse().expect("shape number");
    let lod = if args[2] == "near" {
        Lod::Near
    } else {
        Lod::Far
    };
    let height: f32 = args[3].parse().expect("height");
    let (x, z) = if args.len() >= 7 {
        (args[5].parse().unwrap(), args[6].parse().unwrap())
    } else {
        (12.5, -7.25)
    };
    let inst = Instance {
        position: [x, 0.0, z],
        scale: height,
        rotation_y: 0.0,
    };
    let mut out = std::io::BufWriter::new(std::fs::File::create(&args[4])?);
    let mut tris = 0;
    for (material, mesh) in tree_meshes(kind, shape, &inst, lod) {
        let name = match material {
            ForestMaterial::Plain => "plain",
            ForestMaterial::BarkSpruce => "bark_spruce",
            ForestMaterial::BarkPine => "bark_pine",
            ForestMaterial::BarkOak => "bark_oak",
            ForestMaterial::BarkBirch => "bark_birch",
            ForestMaterial::Conifer => "foliage_conifer",
            ForestMaterial::Broadleaf => "foliage_broadleaf",
        };
        writeln!(out, "m {name}")?;
        for i in 0..mesh.positions.len() {
            let (p, n, c) = (mesh.positions[i], mesh.normals[i], mesh.colors[i]);
            let uv = mesh.uvs.get(i).copied().unwrap_or([0.0, 0.0]);
            writeln!(
                out,
                "v {} {} {} {} {} {} {} {} {} {} {}",
                p[0], p[1], p[2], n[0], n[1], n[2], c[0], c[1], c[2], uv[0], uv[1]
            )?;
        }
        for t in mesh.indices.chunks(3) {
            writeln!(out, "f {} {} {}", t[0], t[1], t[2])?;
        }
        tris += mesh.triangle_count();
    }
    eprintln!("{tris} triangles");
    Ok(())
}
