//! Probe: discover the node kinds the vendored-C grammars (nix, vbnet, cfml)
//! produce via the production `grammar_for` path, and empirically test whether
//! template languages (vue/svelte/astro -> typescript, razor -> c-sharp) yield
//! clean symbols when parsed whole-file.
//! Run: cargo run -p code-intelligence --features parser-b2-batch2 --example grammar_probe

use code_intelligence::parsers::grammars::grammar_for;
use tree_sitter::{Node, Parser};

fn walk(n: Node, depth: usize, out: &mut Vec<String>) {
    if depth > 14 {
        return;
    }
    let kind = n.kind().to_string();
    if kind == "ERROR" || kind == "MISSING" {
        return;
    }
    out.push(format!("{:w$}{kind}", kind, w = depth * 2));
    for i in 0..n.child_count() {
        if let Some(c) = n.child(i) {
            walk(c, depth + 1, out);
        }
    }
}

fn tree_summary(label: &str, lang: &tree_sitter::Language, src: &str) {
    let mut parser = Parser::new();
    parser.set_language(lang).expect("set language");
    let tree = parser.parse(src, None).expect("parse");
    let mut out = Vec::new();
    walk(tree.root_node(), 0, &mut out);
    let unique: std::collections::BTreeSet<String> =
        out.iter().map(|s| s.trim().to_string()).collect();
    println!(
        "===== {label} node kinds ({} lines) =====",
        src.lines().count()
    );
    for k in unique {
        println!("  {k}");
    }
    let mut errors = 0usize;
    let mut stack = vec![tree.root_node()];
    while let Some(n) = stack.pop() {
        if n.kind() == "ERROR" {
            errors += 1;
        }
        for i in 0..n.child_count() {
            if let Some(c) = n.child(i) {
                stack.push(c);
            }
        }
    }
    println!("  [ERROR nodes: {errors}]");
    println!();
}

fn main() {
    // Vendored-C grammars through the production path.
    for lang in ["nix", "vbnet", "cfml"] {
        match grammar_for(lang) {
            Some(g) => println!(
                "grammar_for({lang}) = OK (node_kind_count = {})",
                g.node_kind_count()
            ),
            None => println!("grammar_for({lang}) = NONE (feature off?)"),
        }
    }
    println!();

    #[cfg(feature = "parser-b2-batch2")]
    {
        let nix = grammar_for("nix").expect("nix grammar");
        let vbnet = grammar_for("vbnet").expect("vbnet grammar");
        let cfml = grammar_for("cfml").expect("cfml grammar");

        let nix_src = "{
  hello = {
    description = builtins.toString 1;
  };
  foo = builtins.interpret 1;
}";
        tree_summary("nix", &nix, nix_src);

        let vbnet_src = "Module Hello
    Sub greet()
        Dim msg As String
        Console.WriteLine(msg)
    End Sub
    Function add(a As Integer, b As Integer) As Integer
        Return a + b
    End Function
End Module";
        tree_summary("vbnet", &vbnet, vbnet_src);

        let cf_src = "<cfscript>
function greet(name) {
    var msg = \"Hello, \" & name;
    return msg;
}
x = 1;
</cfscript>
<cfset y = 2>
<cfoutput>#x#</cfoutput>";
        tree_summary("cfml", &cfml, cf_src);
    }

    // Alias hypothesis: template languages.
    if let Some(ts) = grammar_for("typescript") {
        let vue_src = "<template>
  <div>{{ msg }}</div>
</template>
<script>
export default {
  data() { return { msg: 'hi' } }
}
</script>";
        tree_summary("VUE-as-typescript(alias-hypothesis)", &ts, vue_src);

        let svelte_src = "<script>
export function add(a, b) { return a + b; }
class Store {
  set(v) { this.v = v; }
}
</script>
<button on:click={() => add(1, 2)}>add</button>";
        tree_summary("SVELTE-as-typescript(alias-hypothesis)", &ts, svelte_src);
    }
    if let Some(csharp) = grammar_for("csharp") {
        let razor_src = "@page
@using System
@using Microsoft.AspNetCore.Components

<h1>Hello, @Name</h1>

@code {
    [Parameter]
    public string Name { get; set; }
}";
        tree_summary("RAZOR-as-csharp(alias-hypothesis)", &csharp, razor_src);
    }
}
