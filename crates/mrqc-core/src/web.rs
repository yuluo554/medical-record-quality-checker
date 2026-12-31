//! Axum Web 面板（feature `web`）：GET /、GET /api/status、POST /api/check（multipart）。
//! /docs、/redoc、openapi 均不注册（0 外链纪律）。

use crate::web_logic;

#[cfg(feature = "web")]
mod imp {
    use axum::extract::Multipart;
    use axum::http::{header, StatusCode};
    use axum::response::{Html, IntoResponse, Response};
    use axum::routing::{get, post};
    use axum::Router;
    use organ_core::json::JsonValue;

    use crate::web_logic::{error_detail_json, handle_check_files, page_html, status_json};

    fn json_response(status: StatusCode, payload: &JsonValue) -> Response {
        (
            status,
            [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
            payload.to_python_compact(),
        )
            .into_response()
    }

    async fn index() -> Html<String> {
        Html(page_html())
    }

    async fn status() -> Response {
        json_response(StatusCode::OK, &status_json())
    }

    async fn check(mut multipart: Multipart) -> Response {
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        loop {
            match multipart.next_field().await {
                Ok(Some(field)) => {
                    let name = field.file_name().unwrap_or("upload.txt").to_string();
                    match field.bytes().await {
                        Ok(bytes) => files.push((name, bytes.to_vec())),
                        Err(e) => {
                            return json_response(
                                StatusCode::BAD_REQUEST,
                                &error_detail_json(&format!("上传读取失败：{}", e)),
                            )
                        }
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    return json_response(
                        StatusCode::BAD_REQUEST,
                        &error_detail_json(&format!("multipart 解析失败：{}", e)),
                    )
                }
            }
        }
        match handle_check_files(&files) {
            Ok(payload) => json_response(StatusCode::OK, &payload),
            Err(msg) => json_response(StatusCode::INTERNAL_SERVER_ERROR, &error_detail_json(&msg)),
        }
    }

    pub fn router() -> Router {
        Router::new()
            .route("/", get(index))
            .route("/api/status", get(status))
            .route("/api/check", post(check))
    }

    pub fn serve(host: &str, port: u16) -> Result<(), String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("tokio runtime: {}", e))?;
        runtime.block_on(async move {
            let addr = format!("{}:{}", host, port);
            let listener = tokio::net::TcpListener::bind(&addr)
                .await
                .map_err(|e| format!("监听 {} 失败：{}", addr, e))?;
            axum::serve(listener, router())
                .await
                .map_err(|e| format!("服务异常：{}", e))?;
            Ok(())
        })
    }
}

/// 启动 Web 面板（未启用 web feature 时返回缺依赖提示）。
pub fn serve(host: &str, port: u16) -> Result<(), String> {
    #[cfg(feature = "web")]
    {
        imp::serve(host, port)
    }
    #[cfg(not(feature = "web"))]
    {
        let _ = (host, port);
        Err("Web 面板需要 web 组件：请重新构建启用 --features web".to_string())
    }
}

pub fn web_available() -> bool {
    web_logic::web_available()
}

/// Build the axum router (feature `web`; exposed for tests / embedding).
#[cfg(feature = "web")]
pub fn build_router() -> axum::Router {
    imp::router()
}
