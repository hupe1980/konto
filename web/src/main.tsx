import { lazy, StrictMode, Suspense } from "react";
import { createRoot } from "react-dom/client";
import { Portal } from "./Portal.tsx";
import "./design/tokens.css";

// Its own chunk: a customer never downloads the gallery.
const Gallery = lazy(() => import("./Gallery.tsx"));

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      {new URLSearchParams(location.search).has("gallery") ? (
        <Suspense>
          <Gallery />
        </Suspense>
      ) : (
        <Portal />
      )}
    </StrictMode>,
  );
}
