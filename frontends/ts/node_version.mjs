// The oldest Node a script of this folder runs on (issue #385). A script
// imports this file before every other one, so an older Node is named, and
// what to do about it, before anything is read.
//
// Node 22 runs the scripts too, but not inside the memory a frontend has:
// rustport adds the region V8 keeps for compiled code to the data limit
// (`node_limits` in src/frontend.rs), and only from Node 24 on does V8 map
// that region when `node` starts. Before, the addition is memory the script
// can fill. `engines` in package.json says 24 as well, but npm only warns.

const OLDEST_NODE = 24;

const { node } = process.versions;
if (!(Number.parseInt(node, 10) >= OLDEST_NODE)) {
  process.stderr.write(`Node ${OLDEST_NODE} 이상이 필요합니다. PATH의 node는 ${node}입니다: ${process.execPath}\n`);
  process.exit(2);
}
