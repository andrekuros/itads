import { render } from "preact";
import "./styles.css";
import { App } from "./App";
import { connect } from "./api";

connect();
render(<App />, document.getElementById("app")!);
