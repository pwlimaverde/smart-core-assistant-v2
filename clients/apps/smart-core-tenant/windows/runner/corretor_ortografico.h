#ifndef RUNNER_CORRETOR_ORTOGRAFICO_H_
#define RUNNER_CORRETOR_ORTOGRAFICO_H_

#include <windows.h>

#include <flutter/binary_messenger.h>
#include <flutter/encodable_value.h>
#include <flutter/method_channel.h>

#include <condition_variable>
#include <memory>
#include <mutex>
#include <string>
#include <thread>

// Avisa a thread da janela que há uma verificação pronta.
constexpr UINT kMensagemOrtografia = WM_APP + 2;

// Canal "smartcore/ortografia": o corretor do próprio Windows, em pt-BR.
//
// Método "verificar" com o texto; devolve uma lista de erros, cada um como
// [início, fim, correção, correção, ...] em unidades UTF-16 (as mesmas do
// Dart). Nulo quando um pedido mais novo tomou o lugar deste ou quando o
// Windows não tem o dicionário pt-BR.
//
// A verificação roda numa thread própria, para não travar a digitação. O texto
// não sai do computador e não é guardado.
class CorretorOrtografico {
 public:
  CorretorOrtografico(HWND janela, flutter::BinaryMessenger* mensageiro);
  // Chamar antes de destruir o engine: responde o que ficou pendente.
  ~CorretorOrtografico();

  CorretorOrtografico(const CorretorOrtografico&) = delete;
  CorretorOrtografico& operator=(const CorretorOrtografico&) = delete;

  // Entrega o resultado ao Dart. Só na thread da janela (kMensagemOrtografia).
  void Entregar();

 private:
  using Valor = flutter::EncodableValue;
  using Resposta = std::unique_ptr<flutter::MethodResult<Valor>>;

  void Verificar(std::wstring texto, Resposta resposta);
  void Trabalhar();

  const HWND janela_;
  std::unique_ptr<flutter::MethodChannel<Valor>> canal_;

  // O pedido que a tela espera. Só a thread da janela mexe nele.
  Resposta esperando_;
  unsigned numero_esperado_ = 0;

  // Daqui para baixo, protegido por |trava_|.
  std::mutex trava_;
  std::condition_variable aviso_;
  bool ha_pedido_ = false;
  bool encerrar_ = false;
  std::wstring texto_;
  unsigned numero_pedido_ = 0;
  Valor resultado_;
  unsigned numero_resultado_ = 0;

  std::thread trabalhador_;
};

#endif  // RUNNER_CORRETOR_ORTOGRAFICO_H_
