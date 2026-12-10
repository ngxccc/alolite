const VERTEX_SHADER_SRC = `#version 300 es
out vec2 v_uv;
void main() {
  vec2 pos = vec2((gl_VertexID & 1) * 4 - 1, (gl_VertexID & 2) * 2 - 1);
  v_uv = vec2((pos.x + 1.0) * 0.5, (1.0 - pos.y) * 0.5);
  gl_Position = vec4(pos, 0.0, 1.0);
}
`;

const FRAGMENT_SHADER_SRC = `#version 300 es
precision mediump float;

in vec2 v_uv;
out vec4 outColor;

uniform int u_format;
uniform sampler2D u_tex_y;
uniform sampler2D u_tex_u;
uniform sampler2D u_tex_v;
uniform sampler2D u_tex_uv;
uniform sampler2D u_tex_rgba;

void main() {
  if (u_format == 2) {
    outColor = texture(u_tex_rgba, v_uv);
    return;
  }

  float y = texture(u_tex_y, v_uv).r;
  float u;
  float v;
  if (u_format == 0) {
    u = texture(u_tex_u, v_uv).r;
    v = texture(u_tex_v, v_uv).r;
  } else {
    vec2 uv = texture(u_tex_uv, v_uv).rg;
    u = uv.x;
    v = uv.y;
  }

  float cy = max(y - (16.0 / 255.0), 0.0) * 1.16438356;
  float du = u - 0.5;
  float dv = v - 0.5;

  float r = clamp(cy + 1.59602678 * dv, 0.0, 1.0);
  float g = clamp(cy - 0.39176229 * du - 0.81296765 * dv, 0.0, 1.0);
  float b = clamp(cy + 2.01723214 * du, 0.0, 1.0);
  outColor = vec4(r, g, b, 1.0);
}
`;

function compileShader(
  gl: WebGL2RenderingContext,
  type: number,
  source: string,
): WebGLShader | null {
  const shader = gl.createShader(type);
  if (!shader) {
    return null;
  }
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    gl.deleteShader(shader);
    return null;
  }
  return shader;
}

function createLinearTexture(gl: WebGL2RenderingContext): WebGLTexture {
  const tex = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, tex);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  return tex;
}

function clampByte(val: number): number {
  return val < 0 ? 0 : val > 255 ? 255 : val | 0;
}

/**
 * GPU-accelerated WebGL2 renderer supporting I420, NV12, and WebCodecs VideoFrame
 * uploads on a single canvas, with Canvas2D fallback when WebGL2 is unavailable.
 */
export class WebGlYuvRenderer {
  private readonly canvas: HTMLCanvasElement;
  private gl: WebGL2RenderingContext | null = null;
  private ctx2d: CanvasRenderingContext2D | null = null;
  private program: WebGLProgram | null = null;
  private uFormatLoc: WebGLUniformLocation | null = null;
  private texY: WebGLTexture | null = null;
  private texU: WebGLTexture | null = null;
  private texV: WebGLTexture | null = null;
  private texUv: WebGLTexture | null = null;
  private texRgba: WebGLTexture | null = null;
  private texWidth = 0;
  private texHeight = 0;
  private texFormat: "i420" | "nv12" | null = null;
  private contextLost = false;
  private disposed = false;
  private fallbackImageData: ImageData | null = null;

  private readonly onContextLost = (e: Event) => {
    e.preventDefault();
    this.contextLost = true;
    this.texWidth = 0;
    this.texHeight = 0;
    this.texFormat = null;
  };

  private readonly onContextRestored = () => {
    if (this.disposed) {
      return;
    }
    this.contextLost = false;
    this.initWebGl();
  };

  constructor(canvas: HTMLCanvasElement) {
    this.canvas = canvas;
    this.canvas.addEventListener("webglcontextlost", this.onContextLost);
    this.canvas.addEventListener("webglcontextrestored", this.onContextRestored);
    this.initWebGl();
  }

  private initWebGl(): void {
    const gl = this.canvas.getContext("webgl2", {
      alpha: false,
      antialias: false,
      depth: false,
      stencil: false,
      preserveDrawingBuffer: false,
      powerPreference: "low-power",
    });
    if (!gl) {
      this.gl = null;
      this.ctx2d = this.canvas.getContext("2d");
      return;
    }

    const vs = compileShader(gl, gl.VERTEX_SHADER, VERTEX_SHADER_SRC);
    const fs = compileShader(gl, gl.FRAGMENT_SHADER, FRAGMENT_SHADER_SRC);
    if (!vs || !fs) {
      if (vs) gl.deleteShader(vs);
      if (fs) gl.deleteShader(fs);
      this.gl = null;
      return;
    }

    const program = gl.createProgram();
    gl.attachShader(program, vs);
    gl.attachShader(program, fs);
    gl.linkProgram(program);
    gl.deleteShader(vs);
    gl.deleteShader(fs);

    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      gl.deleteProgram(program);
      return;
    }

    const texY = createLinearTexture(gl);
    const texU = createLinearTexture(gl);
    const texV = createLinearTexture(gl);
    const texUv = createLinearTexture(gl);
    const texRgba = createLinearTexture(gl);

    gl.useProgram(program);
    gl.uniform1i(gl.getUniformLocation(program, "u_tex_y"), 0);
    gl.uniform1i(gl.getUniformLocation(program, "u_tex_u"), 1);
    gl.uniform1i(gl.getUniformLocation(program, "u_tex_v"), 2);
    gl.uniform1i(gl.getUniformLocation(program, "u_tex_uv"), 3);
    gl.uniform1i(gl.getUniformLocation(program, "u_tex_rgba"), 4);

    this.gl = gl;
    this.program = program;
    this.uFormatLoc = gl.getUniformLocation(program, "u_format");
    this.texY = texY;
    this.texU = texU;
    this.texV = texV;
    this.texUv = texUv;
    this.texRgba = texRgba;
    this.texWidth = 0;
    this.texHeight = 0;
    this.texFormat = null;
  }

  private ensureCanvasSize(width: number, height: number): void {
    if (this.canvas.width !== width) {
      this.canvas.width = width;
    }
    if (this.canvas.height !== height) {
      this.canvas.height = height;
    }
  }

  drawYuv(format: "i420" | "nv12", width: number, height: number, payload: Uint8Array): boolean {
    if (this.disposed || this.contextLost || width <= 0 || height <= 0) {
      return false;
    }
    const ySize = width * height;
    const uvWidth = width >> 1;
    const uvHeight = height >> 1;
    const uvPlaneSize = uvWidth * uvHeight;
    if (payload.byteLength < ySize + uvPlaneSize * 2) {
      return false;
    }

    this.ensureCanvasSize(width, height);

    if (this.gl && this.program && this.texY && this.texU && this.texV && this.texUv) {
      const gl = this.gl;
      if (gl.isContextLost()) {
        this.contextLost = true;
        return false;
      }
      gl.viewport(0, 0, width, height);
      gl.useProgram(this.program);
      gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);

      const realloc =
        this.texWidth !== width || this.texHeight !== height || this.texFormat !== format;
      const yPlane = payload.subarray(0, ySize);

      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, this.texY);
      if (realloc) {
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.R8, width, height, 0, gl.RED, gl.UNSIGNED_BYTE, yPlane);
      } else {
        gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, width, height, gl.RED, gl.UNSIGNED_BYTE, yPlane);
      }

      if (format === "i420") {
        const uPlane = payload.subarray(ySize, ySize + uvPlaneSize);
        const vPlane = payload.subarray(ySize + uvPlaneSize, ySize + uvPlaneSize * 2);

        gl.activeTexture(gl.TEXTURE1);
        gl.bindTexture(gl.TEXTURE_2D, this.texU);
        if (realloc) {
          gl.texImage2D(
            gl.TEXTURE_2D,
            0,
            gl.R8,
            uvWidth,
            uvHeight,
            0,
            gl.RED,
            gl.UNSIGNED_BYTE,
            uPlane,
          );
        } else {
          gl.texSubImage2D(
            gl.TEXTURE_2D,
            0,
            0,
            0,
            uvWidth,
            uvHeight,
            gl.RED,
            gl.UNSIGNED_BYTE,
            uPlane,
          );
        }

        gl.activeTexture(gl.TEXTURE2);
        gl.bindTexture(gl.TEXTURE_2D, this.texV);
        if (realloc) {
          gl.texImage2D(
            gl.TEXTURE_2D,
            0,
            gl.R8,
            uvWidth,
            uvHeight,
            0,
            gl.RED,
            gl.UNSIGNED_BYTE,
            vPlane,
          );
        } else {
          gl.texSubImage2D(
            gl.TEXTURE_2D,
            0,
            0,
            0,
            uvWidth,
            uvHeight,
            gl.RED,
            gl.UNSIGNED_BYTE,
            vPlane,
          );
        }
        gl.uniform1i(this.uFormatLoc, 0);
      } else {
        const uvPlane = payload.subarray(ySize, ySize + uvPlaneSize * 2);
        gl.activeTexture(gl.TEXTURE3);
        gl.bindTexture(gl.TEXTURE_2D, this.texUv);
        if (realloc) {
          gl.texImage2D(
            gl.TEXTURE_2D,
            0,
            gl.RG8,
            uvWidth,
            uvHeight,
            0,
            gl.RG,
            gl.UNSIGNED_BYTE,
            uvPlane,
          );
        } else {
          gl.texSubImage2D(
            gl.TEXTURE_2D,
            0,
            0,
            0,
            uvWidth,
            uvHeight,
            gl.RG,
            gl.UNSIGNED_BYTE,
            uvPlane,
          );
        }
        gl.uniform1i(this.uFormatLoc, 1);
      }

      this.texWidth = width;
      this.texHeight = height;
      this.texFormat = format;
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      return true;
    }

    if (!this.ctx2d) {
      return false;
    }

    if (
      !this.fallbackImageData ||
      this.fallbackImageData.width !== width ||
      this.fallbackImageData.height !== height
    ) {
      this.fallbackImageData = this.ctx2d.createImageData(width, height);
    }
    const rgba = this.fallbackImageData.data;
    for (let row = 0; row < height; row += 1) {
      const yRow = row * width;
      const uvRow = (row >> 1) * uvWidth;
      for (let col = 0; col < width; col += 1) {
        const yVal = payload[yRow + col] ?? 0;
        const uvIdx = uvRow + (col >> 1);
        const uVal =
          format === "i420" ? (payload[ySize + uvIdx] ?? 128) : (payload[ySize + uvIdx * 2] ?? 128);
        const vVal =
          format === "i420"
            ? (payload[ySize + uvPlaneSize + uvIdx] ?? 128)
            : (payload[ySize + uvIdx * 2 + 1] ?? 128);
        const c = yVal - 16;
        const d = uVal - 128;
        const e = vVal - 128;
        const out = (yRow + col) * 4;
        rgba[out] = clampByte((298 * c + 409 * e + 128) >> 8);
        rgba[out + 1] = clampByte((298 * c - 100 * d - 208 * e + 128) >> 8);
        rgba[out + 2] = clampByte((298 * c + 516 * d + 128) >> 8);
        rgba[out + 3] = 255;
      }
    }
    this.ctx2d.putImageData(this.fallbackImageData, 0, 0);
    return true;
  }

  drawVideoFrame(frame: VideoFrame): boolean {
    if (this.disposed || this.contextLost) {
      return false;
    }
    const width = frame.displayWidth || frame.codedWidth;
    const height = frame.displayHeight || frame.codedHeight;
    if (width <= 0 || height <= 0) {
      return false;
    }
    this.ensureCanvasSize(width, height);

    if (this.gl && this.program && this.texRgba) {
      const gl = this.gl;
      if (gl.isContextLost()) {
        this.contextLost = true;
        return false;
      }
      gl.viewport(0, 0, width, height);
      gl.useProgram(this.program);
      gl.pixelStorei(gl.UNPACK_ALIGNMENT, 4);
      gl.activeTexture(gl.TEXTURE4);
      gl.bindTexture(gl.TEXTURE_2D, this.texRgba);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, frame);
      gl.uniform1i(this.uFormatLoc, 2);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      return true;
    }

    if (this.ctx2d) {
      this.ctx2d.drawImage(frame, 0, 0, width, height);
      return true;
    }
    return false;
  }

  dispose(): void {
    this.disposed = true;
    this.canvas.removeEventListener("webglcontextlost", this.onContextLost);
    this.canvas.removeEventListener("webglcontextrestored", this.onContextRestored);
    if (this.gl) {
      if (this.texY) this.gl.deleteTexture(this.texY);
      if (this.texU) this.gl.deleteTexture(this.texU);
      if (this.texV) this.gl.deleteTexture(this.texV);
      if (this.texUv) this.gl.deleteTexture(this.texUv);
      if (this.texRgba) this.gl.deleteTexture(this.texRgba);
      if (this.program) this.gl.deleteProgram(this.program);
    }
    this.gl = null;
    this.ctx2d = null;
    this.program = null;
    this.uFormatLoc = null;
    this.texY = null;
    this.texU = null;
    this.texV = null;
    this.texUv = null;
    this.texRgba = null;
    this.fallbackImageData = null;
  }
}
